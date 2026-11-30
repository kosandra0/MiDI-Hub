//! Independent WinMM client used as the "other application" in end-to-end tests.
//! It runs in its own process and uses only the operating system's device list.
//!
//!   midi_probe list
//!   midi_probe listen <input name> <count> <timeout ms>
//!   midi_probe send <output name> <hex bytes>...
//!   midi_probe watch <times> <interval ms>
use midi_hub_engine::backend::winmm::WinMmBackend;
use midi_hub_engine::backend::{Inbound, InputOptions, MidiBackend};
use midi_hub_engine::core::{Direction, Message};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut winmm = WinMmBackend::new();
    let endpoints = winmm.enumerate()?;
    let find = |name: &str, direction: Direction| {
        endpoints
            .iter()
            .find(|e| e.name == name && e.direction == direction)
            .map(|e| e.id.clone())
            .ok_or_else(|| format!("no {direction:?} named {name}"))
    };
    match args.first().map(String::as_str) {
        Some("list") => {
            for e in &endpoints {
                println!("{}\t{}", if e.direction == Direction::Source { "input" } else { "output" }, e.name);
            }
        }
        Some("listen") if args.len() == 4 => {
            let id = find(&args[1], Direction::Source)?;
            let wanted: usize = args[2].parse()?;
            let deadline = Instant::now() + Duration::from_millis(args[3].parse()?);
            let (tx, rx) = mpsc::channel();
            let _input = winmm.open_input(
                &id,
                InputOptions { max_sysex: 65_536 },
                Arc::new(move |i| {
                    if let Inbound::Message(e) = i {
                        let _ = tx.send(e.message);
                    }
                }),
            )?;
            println!("ready");
            for _ in 0..wanted {
                let m = rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))?;
                println!("{}", hex(m.bytes()));
            }
        }
        // Repeated enumeration in one long-lived process (hot-plug behaviour).
        Some("watch") if args.len() == 3 => {
            for _ in 0..args[1].parse::<u32>()? {
                let names: Vec<_> =
                    winmm.enumerate()?.into_iter().filter(|e| e.direction == Direction::Source).map(|e| e.name).collect();
                println!("{names:?}");
                std::thread::sleep(Duration::from_millis(args[2].parse()?));
            }
        }
        Some("send") if args.len() >= 3 => {
            let id = find(&args[1], Direction::Destination)?;
            let mut out = winmm.open_output(&id)?;
            for group in &args[2..] {
                let bytes = group
                    .split([' ', ','])
                    .filter(|s| !s.is_empty())
                    .map(|s| u8::from_str_radix(s, 16))
                    .collect::<Result<Vec<_>, _>>()?;
                out.send(&Message::new(&bytes).ok_or("invalid message")?)?;
            }
            println!("sent");
        }
        _ => return Err("usage: midi_probe list | listen <name> <count> <ms> | send <name> <hex>...".into()),
    }
    Ok(())
}
