//! Test helper standing in for loopMIDI: a separate process that publishes
//! temporary loopback ports (what is sent to a port comes back from it).
//! Ports vanish when this process ends, which simulates unplugging a device.
//!
//!   loopback_host <port name>...      (exits when stdin closes)
use midi_hub_engine::backend::{Inbound, InputOptions, MidiBackend, VirtualEndpointProvider};
use midi_hub_provider_tevirtualmidi::TeVirtualMidi;
use std::io::Read;
use std::sync::{mpsc, Arc};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let names: Vec<String> = std::env::args().skip(1).collect();
    if names.is_empty() {
        return Err("usage: loopback_host <port name>...".into());
    }
    let mut provider = TeVirtualMidi::new();
    let mut inputs = vec![];
    for (i, name) in names.iter().enumerate() {
        let id = format!("h{i}");
        provider.create_port(&id, name)?;
        let mut out = provider.open_output(&format!("virtual:{id}:out"))?;
        let (tx, rx) = mpsc::channel();
        inputs.push(provider.open_input(
            &format!("virtual:{id}:in"),
            InputOptions { max_sysex: 65_536 },
            Arc::new(move |event| {
                if let Inbound::Message(e) = event {
                    let _ = tx.send(e.message);
                }
            }),
        )?);
        std::thread::spawn(move || {
            while let Ok(message) = rx.recv() {
                let _ = out.send(&message);
            }
        });
    }
    println!("ready");
    std::io::stdin().read_to_end(&mut Vec::new())?;
    Ok(())
}
