// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn console_alone_reaches_the_host() {
    configuration(Layout::Console, 2);
}

#[test]
fn console_and_midi_reach_the_host() {
    let c = configuration(Layout::Midi, 4);
    assert_eq!(c.len(), 217);
    assert_eq!(c.len(), config_len(false));
    assert!(c.len() + MARGIN <= CONTROL_BUF, "{} B", c.len());
    // MIDIStreaming's class-specific total: from its MS header to the end.
    let ms = c
        .windows(3)
        .position(|w| w == [7, 0x24, 0x01])
        .expect("an MS header");
    assert_eq!(c.len() - ms, usize::from(ms_total(CABLES)));
}

/// The audio layout's size, held to the byte: it sits 7 B under the
/// control buffer, so any growth is a decision (ADR 0248), not a drift.
#[test]
fn audio_configuration_fits_the_control_buffer() {
    let c = configuration(Layout::Audio, 5);
    assert_eq!(c.len(), 249);
    assert_eq!(c.len(), config_len(true));
    assert!(CONTROL_BUF - c.len() >= 7);
    // MIDI's class-specific block is unchanged by the stream before it:
    // from its MS header (AS general shares its first bytes) to the end.
    let ms = c
        .windows(3)
        .rposition(|w| w == [7, 0x24, 0x01])
        .expect("an MS header");
    assert_eq!(c.len() - ms, usize::from(ms_total(1)));
}

/// Every descriptor of the audio layout in order: the console's function,
/// then one Audio function of AudioControl, the streaming interface (alt
/// 0 empty, alt 1 the stereo 48 kHz 24-bit stream on one asynchronous
/// isochronous IN) and MIDIStreaming.
#[test]
fn audio_configuration_parses_whole() {
    let c = configuration(Layout::Audio, 5);
    let d = chain(&c);
    let kinds: Vec<(u8, u8)> = d.iter().map(|x| (x[0], x[1])).collect();
    assert_eq!(
        kinds[..12],
        [
            (9, 2),    // configuration
            (8, 0x0B), // CDC's IAD
            (9, 4),    // CDC communication
            (5, 0x24), // header
            (4, 0x24), // ACM
            (5, 0x24), // union
            (5, 0x24), // call management
            (7, 5),    // notification IN
            (9, 4),    // CDC data
            (7, 5),    // bulk OUT
            (7, 5),    // bulk IN
            (8, 0x0B), // audio's IAD
        ]
    );
    // The configuration: self-powered, 100 mA.
    assert_eq!((d[0][5], d[0][7], d[0][8]), (1, 0xC0, 50));
    // The IADs: CDC over interfaces 0–1, Audio over 2–4.
    assert_eq!(d[1][2..7], [0, 2, 0x02, 0x02, 0x00]);
    assert_eq!(d[11][2..7], [2, 3, 0x01, 0x00, 0x00]);

    // AudioControl: no endpoint; its header lists the stream and MIDI, and
    // its wTotalLength is the header and the terminals.
    let ac = &d[12..16];
    assert_eq!(ac[0][..], [9, 4, 2, 0, 0, 0x01, 0x01, 0x00, 0]);
    let hdr = ac[1];
    assert_eq!(hdr[..5], [10, 0x24, 0x01, 0x00, 0x01]);
    let total: usize = ac[1..].iter().map(|x| x.len()).sum();
    assert_eq!(usize::from(le16(hdr, 5)), total);
    assert_eq!(hdr[7..], [2, 3, 4]);
    // Input terminal 1, a line connector, stereo L R; output terminal 2,
    // USB streaming, fed by 1.
    let it = ac[2];
    assert_eq!((it[0], it[2], it[3], le16(it, 4)), (12, 0x02, 1, 0x0603));
    assert_eq!((it[7], le16(it, 8)), (2, 0x0003));
    let ot = ac[3];
    assert_eq!((ot[0], ot[2], ot[3], le16(ot, 4)), (9, 0x03, 2, 0x0101));
    assert_eq!(ot[7], 1);

    // The stream: alt 0 with no endpoint, alt 1 with one.
    let st = &d[16..22];
    assert_eq!(st[0][..], [9, 4, 3, 0, 0, 0x01, 0x02, 0x00, 0]);
    assert_eq!(st[1][..], [9, 4, 3, 1, 1, 0x01, 0x02, 0x00, 0]);
    // AS general: linked to the output terminal, PCM.
    assert_eq!(st[2][..], [7, 0x24, 0x01, 2, 1, 0x01, 0x00]);
    // Type I: 2 channels, 3-byte subframes, 24 bits, one rate.
    let f = st[3];
    assert_eq!(f[..8], [11, 0x24, 0x02, 0x01, 2, 3, 24, 1]);
    assert_eq!(u32::from_le_bytes([f[8], f[9], f[10], 0]), uac::RATE);
    // The endpoint: UAC1's 9 bytes, IN, isochronous asynchronous data,
    // room for half again the nominal (Linux's), every frame, no sync.
    let ep = st[4];
    assert_eq!((ep[0], ep[1]), (9, 5));
    assert_eq!(ep[2] & 0x80, 0x80, "an IN endpoint");
    assert_eq!(ep[3], 0x05);
    let max = usize::from(le16(ep, 4));
    assert_eq!(max, usize::from(uac::PACKET));
    assert!(((uac::NOMINAL + 1) * uac::FRAME_BYTES..=1023).contains(&max));
    assert_eq!(max % uac::FRAME_BYTES, 0);
    assert_eq!(ep[6..], [1, 0, 0]);
    // Its class-specific endpoint: no controls, no lock delay.
    assert_eq!(st[5][..], [7, 0x25, 0x01, 0x00, 0, 0, 0]);

    // MIDIStreaming, then its jacks and two bulk endpoints of 64.
    assert_eq!(d[22][..], [9, 4, 4, 0, 2, 0x01, 0x03, 0x00, 0]);
    let eps: Vec<&&[u8]> = d[23..].iter().filter(|x| x[1] == 5).collect();
    assert_eq!(eps.len(), 2);
    for e in eps {
        assert_eq!((e[0], e[3], le16(e, 4)), (9, 0x02, 64));
    }

    // Each interface's bNumEndpoints is the endpoints that follow it.
    let mut ifaces = Vec::new();
    for x in &d {
        match x[1] {
            4 => ifaces.push((x[2], x[3], x[4], 0u8)),
            5 => ifaces.last_mut().unwrap().3 += 1,
            _ => {}
        }
    }
    for (n, alt, want, got) in &ifaces {
        assert_eq!(want, got, "interface {n} alt {alt}");
    }
    // Every endpoint address once.
    let mut addrs: Vec<u8> = d.iter().filter(|x| x[1] == 5).map(|x| x[2]).collect();
    let all = addrs.len();
    addrs.sort();
    addrs.dedup();
    assert_eq!(addrs.len(), all);
}

/// The host starts the stream with SET_INTERFACE: alt 1 is taken and read
/// back, alt 2 stalls, alt 0 stops it; MIDI's and AudioControl's only
/// setting is still taken.
#[test]
fn audio_alt_settings_reach_the_class() {
    let a = session(
        Layout::Audio,
        &[
            get_interface(Iface::Capture),
            set_interface(Iface::Capture, 1),
            get_interface(Iface::Capture),
            set_interface(Iface::Capture, 2),
            get_interface(Iface::Capture),
            set_interface(Iface::Capture, 0),
            get_interface(Iface::Capture),
            set_interface(Iface::MidiStreaming, 0),
            set_interface(Iface::AudioControl, 0),
        ],
    );
    let read = |i: usize| (a[i].sent.clone(), a[i].stalled);
    assert_eq!(read(0), (vec![0], false));
    assert!(!a[1].stalled);
    assert_eq!(read(2), (vec![1], false));
    assert!(a[3].stalled, "alt 2 is no setting");
    assert_eq!(read(4), (vec![1], false));
    assert!(!a[5].stalled);
    assert_eq!(read(6), (vec![0], false));
    assert!(!a[7].stalled && !a[8].stalled);
}

#[test]
fn device_strings_and_bos_reach_the_host() {
    for layout in [Layout::Midi, Layout::Audio] {
        let whole = |kind, index| {
            let (d, stalled) = ask(layout, kind, index);
            assert!(!stalled && !d.is_empty(), "descriptor {kind:?}:{index}");
            d
        };
        assert_eq!(whole(DescriptorKind::Device, 0).len(), 18);
        // Languages, manufacturer, product, serial, the jacks' names.
        for i in 0..4 + cable_count(layout == Layout::Audio) {
            let d = whole(DescriptorKind::String, i);
            assert_eq!(usize::from(d[0]), d.len(), "string {i}");
        }
        assert_eq!(
            whole(DescriptorKind::String, 4),
            b"\x10\x03C\0h\0i\0m\0e\0r\0a\0"
        );
        let b = whole(DescriptorKind::Bos, 0);
        assert_eq!(usize::from(u16::from_le_bytes([b[2], b[3]])), b.len());
    }
}

/// The console alone is a CDC device; with MIDI, a composite of IADs, its
/// bcdDevice the layout's.
#[test]
fn device_class_follows_the_layout() {
    for (layout, class, release) in [
        (Layout::Console, 0x02, None),
        (Layout::Midi, 0xEF, Some(0x0021)),
        (Layout::Audio, 0xEF, Some(0x0030)),
    ] {
        let (d, stalled) = ask(layout, DescriptorKind::Device, 0);
        assert!(!stalled);
        assert_eq!(d[4], class);
        if let Some(r) = release {
            assert_eq!(le16(&d, 12), r);
        }
    }
}

/// The shipping layout with playback: 332 B, past the 256-B buffer,
/// served whole through usb-device's own poll and cut to each wLength
/// (Linux asks 9 first, Windows 255).
#[test]
fn duplex_layout_reaches_the_host_past_the_control_buffer() {
    let want = bytes(&DUPLEX);
    assert_eq!(want.len(), 332);
    assert!(want.len() > CONTROL_BUF);
    assert_eq!(usize::from(le16(&want, 2)), want.len());
    let lens = [9u16, 255, 331, 332, 512, 0x03FF];
    let answers = static_session(
        want.clone(),
        &lens.iter().map(|&len| get_config(len)).collect::<Vec<_>>(),
    );
    for (len, answer) in lens.iter().zip(&answers) {
        assert!(!answer.stalled, "wLength {len}");
        assert_eq!(
            answer.sent,
            want[..usize::from(*len).min(want.len())],
            "wLength {len}"
        );
    }
}

/// The full layout: 375 B, served whole.
#[test]
fn full_layout_reaches_the_host_past_the_control_buffer() {
    let want = bytes(&FULL);
    assert_eq!(want.len(), 375);
    let answers = static_session(want.clone(), &[get_config(9), get_config(0x03FF)]);
    assert!(!answers[0].stalled && !answers[1].stalled);
    assert_eq!(answers[0].sent, want[..9]);
    assert_eq!(answers[1].sent, want);
}
