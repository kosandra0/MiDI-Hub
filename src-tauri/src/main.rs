#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Helper mode: print the device names a newly started program sees, then
    // exit. Used to confirm that a published port is visible to others.
    if std::env::args().nth(1).as_deref() == Some(midi_hub_lib::LIST_ARGUMENT) {
        midi_hub_lib::print_midi_names();
        return;
    }
    midi_hub_lib::run();
}
