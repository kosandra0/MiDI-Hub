//! Standard MIDI File export, checked byte by byte and with `midly`, a parser
//! written independently of MIDI Hub.
use midi_hub_engine::core::ErrorCode;
use midi_hub_engine::engine::recorder::{RecordedEvent, Recording, FORMAT};
use midi_hub_engine::engine::smf::{export, write_vlq, SmfType, TICKS_PER_QUARTER};
use midly::{Format, MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};

fn recording(events: &[(u64, &str, &[u8])]) -> Recording {
    Recording {
        format: FORMAT.into(),
        version: 1,
        created_ms: 0,
        events: events.iter().map(|(t, s, b)| RecordedEvent { t_us: *t, source: (*s).into(), bytes: b.to_vec() }).collect(),
    }
}

/// (absolute tick, event) of one parsed track.
fn timeline<'a>(track: &'a [midly::TrackEvent<'a>]) -> Vec<(u32, TrackEventKind<'a>)> {
    track
        .iter()
        .scan(0u32, |t, e| {
            *t += e.delta.as_int();
            Some((*t, e.kind))
        })
        .collect()
}

fn channel_events(track: &[midly::TrackEvent]) -> Vec<(u32, u8, MidiMessage)> {
    timeline(track)
        .into_iter()
        .filter_map(|(t, k)| match k {
            TrackEventKind::Midi { channel, message } => Some((t, channel.as_int(), message)),
            _ => None,
        })
        .collect()
}

#[test]
fn variable_length_quantities_match_the_specification_table() {
    for (value, bytes) in [
        (0u32, &[0x00][..]),
        (0x40, &[0x40]),
        (0x7F, &[0x7F]),
        (0x80, &[0x81, 0x00]),
        (0x2000, &[0xC0, 0x00]),
        (0x3FFF, &[0xFF, 0x7F]),
        (0x4000, &[0x81, 0x80, 0x00]),
        (0x1F_FFFF, &[0xFF, 0xFF, 0x7F]),
        (0x20_0000, &[0x81, 0x80, 0x80, 0x00]),
        (0x0FFF_FFFF, &[0xFF, 0xFF, 0xFF, 0x7F]),
    ] {
        let mut out = vec![];
        write_vlq(&mut out, value);
        assert_eq!(out, bytes, "{value:#x}");
    }
}

#[test]
fn a_single_track_file_is_exact_byte_for_byte() {
    // 500,000 us is one quarter note at the written tempo: 960 ticks.
    let r = recording(&[(0, "a", &[0x90, 60, 100]), (500_000, "a", &[0x80, 60, 0])]);
    let file = export(&r, SmfType::Single, |s| s.into()).unwrap();
    let expected: &[u8] = &[
        b'M', b'T', b'h', b'd', 0, 0, 0, 6, 0, 0, 0, 1, 0x03, 0xC0, // format 0, one track, 960
        b'M', b'T', b'r', b'k', 0, 0, 0, 20, //
        0x00, 0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20, // tempo 500,000
        0x00, 0x90, 60, 100, //
        0x87, 0x40, 0x80, 60, 0, // 960 ticks later
        0x00, 0xFF, 0x2F, 0x00,
    ];
    assert_eq!(file.bytes, expected);
    assert_eq!((file.summary.events, file.summary.tracks, file.summary.omitted_real_time), (2, 1, 0));
    assert_eq!(TICKS_PER_QUARTER, 960);
}

#[test]
fn every_channel_message_keeps_channel_values_order_and_time() {
    let mut events: Vec<(u64, &str, Vec<u8>)> = vec![];
    let mut t = 0;
    for channel in [0u8, 15] {
        for bytes in [
            vec![0x90 | channel, 0, 1],
            vec![0xA0 | channel, 5, 127],
            vec![0xB0 | channel, 64, 127],
            vec![0xC0 | channel, 12],
            vec![0xD0 | channel, 99],
            vec![0xE0 | channel, 0x7F, 0x7F],
            vec![0x80 | channel, 0, 64],
        ] {
            events.push((t, "a", bytes));
            t += 12_345;
        }
    }
    // Several messages at one instant must stay in recorded order.
    for n in 0..5u8 {
        events.push((t, "a", vec![0x90, n, 100]));
    }
    for n in 0..5u8 {
        events.push((t, "a", vec![0x80, n, 0]));
    }
    let borrowed: Vec<(u64, &str, &[u8])> = events.iter().map(|(t, s, b)| (*t, *s, b.as_slice())).collect();
    let file = export(&recording(&borrowed), SmfType::Single, |s| s.into()).unwrap();
    let smf = Smf::parse(&file.bytes).expect("an independent parser accepts the file");
    assert_eq!(smf.header.format, Format::SingleTrack);
    assert_eq!(smf.header.timing, Timing::Metrical(960.into()));
    let got = channel_events(&smf.tracks[0]);
    assert_eq!(got.len(), events.len());
    for ((tick, channel, message), (t_us, _, bytes)) in got.iter().zip(&events) {
        // Rounded to the nearest tick (about 0.52 ms).
        let exact = *t_us as f64 * 960.0 / 500_000.0;
        assert!((*tick as f64 - exact).abs() <= 0.5, "{tick} for {t_us} us");
        let mut raw = vec![];
        midly::live::LiveEvent::Midi { channel: (*channel).into(), message: *message }.write_std(&mut raw).unwrap();
        assert_eq!(&raw, bytes);
    }
}

#[test]
fn sysex_and_system_common_survive_and_real_time_is_counted_not_hidden() {
    let mut long = vec![0xF0];
    long.extend((0..5000u32).map(|i| (i % 128) as u8));
    long.push(0xF7);
    let r = recording(&[
        (0, "a", &[0xF0, 0x7E, 0x7F, 0x09, 0x01, 0xF7]),
        (1_000, "a", &[0xF8]),
        (2_000, "a", &long),
        (3_000, "a", &[0xF2, 1, 2]),
        (4_000, "a", &[0xFE]),
        (5_000, "a", &[0xFF]),
        (6_000, "a", &[0xF6]),
    ]);
    let file = export(&r, SmfType::Single, |s| s.into()).unwrap();
    assert_eq!((file.summary.events, file.summary.omitted_real_time), (4, 3));
    let smf = Smf::parse(&file.bytes).unwrap();
    let kinds = timeline(&smf.tracks[0]);
    let sysex: Vec<&[u8]> = kinds
        .iter()
        .filter_map(|(_, k)| match k {
            TrackEventKind::SysEx(d) => Some(*d),
            _ => None,
        })
        .collect();
    assert_eq!(sysex.len(), 2);
    assert_eq!(sysex[0], &[0x7E, 0x7F, 0x09, 0x01, 0xF7]);
    assert_eq!(sysex[1], &long[1..]);
    let escaped: Vec<&[u8]> = kinds
        .iter()
        .filter_map(|(_, k)| match k {
            TrackEventKind::Escape(d) => Some(*d),
            _ => None,
        })
        .collect();
    assert_eq!(escaped, [&[0xF2u8, 1, 2][..], &[0xF6]]);
    assert!(matches!(kinds.last().unwrap().1, TrackEventKind::Meta(MetaMessage::EndOfTrack)));
}

#[test]
fn type_one_has_a_tempo_track_and_one_named_track_per_recorded_source() {
    let r = recording(&[
        (0, "in:b", &[0x90, 60, 100]),
        (1_000, "in:a", &[0x91, 62, 100]),
        (2_000, "in:b", &[0x80, 60, 0]),
        (3_000, "in:a", &[0x81, 62, 0]),
    ]);
    let file = export(&r, SmfType::Multi, |s| if s == "in:a" { "Pads".into() } else { "Keys ♪".into() }).unwrap();
    assert_eq!(file.summary.tracks, 3);
    let smf = Smf::parse(&file.bytes).unwrap();
    assert_eq!((smf.header.format, smf.tracks.len()), (Format::Parallel, 3));
    assert!(matches!(smf.tracks[0][0].kind, TrackEventKind::Meta(MetaMessage::Tempo(t)) if t.as_int() == 500_000));
    // Tracks follow the order in which sources first played.
    for (track, name, channel) in [(1, "Keys ♪", 0u8), (2, "Pads", 1)] {
        assert!(matches!(smf.tracks[track][0].kind, TrackEventKind::Meta(MetaMessage::TrackName(n)) if n == name.as_bytes()));
        let events = channel_events(&smf.tracks[track]);
        assert_eq!(events.len(), 2);
        assert!(events.iter().all(|e| e.1 == channel));
    }
    // Delta times are per track but absolute positions stay aligned.
    assert_eq!(channel_events(&smf.tracks[2])[0].0, 2);
    // Every declared chunk length matches the bytes that follow.
    let mut at = 14;
    let mut chunks = 0;
    while at < file.bytes.len() {
        assert_eq!(&file.bytes[at..at + 4], b"MTrk");
        let length = u32::from_be_bytes(file.bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        at += 8 + length;
        assert_eq!(&file.bytes[at - 3..at], &[0xFF, 0x2F, 0x00]);
        chunks += 1;
    }
    assert_eq!((at, chunks), (file.bytes.len(), 3));
}

#[test]
fn notes_still_held_when_recording_stopped_are_ended() {
    let r = recording(&[(0, "a", &[0x90, 60, 100]), (0, "a", &[0x93, 61, 100]), (250_000, "a", &[0xB0, 64, 127])]);
    let file = export(&r, SmfType::Single, |s| s.into()).unwrap();
    assert_eq!(file.summary.closed_notes, 2);
    let smf = Smf::parse(&file.bytes).unwrap();
    let events = channel_events(&smf.tracks[0]);
    let tail: Vec<_> = events[3..].iter().map(|(t, c, m)| (*t, *c, matches!(m, MidiMessage::NoteOff { .. }))).collect();
    assert_eq!(tail, [(480, 0, true), (480, 3, true)]);
}

#[test]
fn empty_malformed_and_oversized_recordings_are_refused_clearly() {
    let fails = |r: &Recording| export(r, SmfType::Single, |s| s.into()).unwrap_err();
    assert_eq!(fails(&recording(&[])).code, ErrorCode::MidiExportFailed);
    assert!(fails(&recording(&[(0, "a", &[0xF8])])).message.contains("clock"));
    // Time going backwards and invalid bytes.
    assert!(fails(&recording(&[(10, "a", &[0x90, 1, 1]), (5, "a", &[0x80, 1, 0])])).message.contains("backwards"));
    assert!(fails(&recording(&[(0, "a", &[0x90, 200, 1])])).message.contains("invalid"));
    assert!(fails(&recording(&[(u64::MAX, "a", &[0x90, 1, 1])])).message.contains("24 hours"));
    let mut many = vec![0xF0];
    many.extend(std::iter::repeat_n(1u8, 1024 * 1024 - 2));
    many.push(0xF7);
    let big: Vec<(u64, &str, &[u8])> = (0..40).map(|i| (i, "a", many.as_slice())).collect();
    assert!(fails(&recording(&big)).message.contains("larger"));
    // More sources than a file can hold tracks for.
    let names: Vec<String> = (0..70_000).map(|i| i.to_string()).collect();
    let crowd: Vec<(u64, &str, &[u8])> =
        names.iter().enumerate().map(|(i, n)| (i as u64, n.as_str(), &[0xC0u8, 1][..])).collect();
    assert!(export(&recording(&crowd), SmfType::Multi, |s| s.into()).unwrap_err().message.contains("sources"));
}
