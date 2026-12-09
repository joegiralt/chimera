// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Two public Sounds a demo names: TEST PAD (into the reverb) and TEST TWO
/// (into the chorus and the delay).
fn demo_sounds() -> Vec<source::Source> {
    let two = BASE
        .replace("S9100002", "S9100003")
        .replace("TEST PAD\"", "TEST TWO\"")
        .replace("\"1200\"", "\"900\"");
    // Trimmed under the chord bar, as a levelled Sound is.
    run(
        &format!("{BASE}OUT.SEND3 = \"0.5\"\n\n{two}OUT.SEND1 = \"0.6\"\nOUT.SEND2 = \"0.4\"\n")
            .replace("trim = \"0\"", "trim = \"-18\""),
    )
    .unwrap()
}

/// A valid demo; each bad test changes one line.
const DEMO: &str = r#"[[project]]
id = "P0000001"
name = "REVERB ROOMS"
try = "Turn TYPE through QUAD, ROOM and HALL"
fx.REVERB.TYPE = "ROOM"
part.1 = "TEST PAD, POLY, CH 1"
part.2 = "TEST TWO, POLY, CH 2"
"#;

fn demo_with(n: usize, with: &str) -> String {
    DEMO.lines()
        .enumerate()
        .map(|(i, l)| if i + 1 == n { with } else { l })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Parse, check against `sounds` and build, as `build::public` runs them.
fn run_demo(text: &str, sounds: &[source::Source]) -> Result<Vec<u8>, String> {
    let demos = project::parse(text)?;
    project::check(&demos, sounds)?;
    let (files, _) = build::demo_files(&demos, sounds)?;
    Ok(files.into_iter().next().expect("one demo").1)
}

fn demo_fails(text: &str, sounds: &[source::Source], line: usize, what: &str) {
    let e = run_demo(text, sounds).expect_err("a bad demo must fail");
    assert!(
        e.contains(&format!("projects.toml:{line}:")) && e.contains(what),
        "want projects.toml:{line} naming {what}, got: {e}"
    );
}

/// The project file read back as a load reads it: checked, then applied.
fn decoded(bytes: &[u8]) -> Box<Project> {
    let (mut p, _) = Project::boxed();
    let mut f = Framer::new(bytes.len() as u32).unwrap();
    let mut c = ProjectCheck::new();
    f.push(bytes, &mut |e| c.event(e)).unwrap();
    f.finish().unwrap();
    c.end().unwrap();
    let mut f = Framer::new(bytes.len() as u32).unwrap();
    let mut d = ProjectDecoder::new_for_test(&mut p);
    f.push(bytes, &mut |e| d.apply(e)).unwrap();
    f.finish().unwrap();
    DecodeInPlace::finish(&mut d).unwrap();
    p
}

#[test]
fn demo_round_trips() {
    let sounds = demo_sounds();
    let bytes = run_demo(DEMO, &sounds).unwrap();
    let (files, entries) = build::demo_files(&project::parse(DEMO).unwrap(), &sounds).unwrap();
    assert_eq!(files[0].0, "P0000001.A");
    assert_eq!(entries[0].name, "REVERB ROOMS");
    let p = decoded(&bytes);
    assert_eq!(p.meta().name().as_str(), "REVERB ROOMS");
    assert_eq!(p.perf().fx.reverb.kind, ReverbType::Room);
    for (i, s) in sounds.iter().enumerate() {
        let part = p.part(PartId::ALL[i]);
        let want = source::to_sound(s).unwrap();
        assert_eq!(part.sound.name.as_str(), s.name.as_str(), "Part {}", i + 1);
        // The Part carries the Sound whole, its own sends with it.
        assert_eq!(sound_crc(&part.sound), sound_crc(&want), "Part {}", i + 1);
        assert_eq!(part.sound.params.out.sends, want.params.out.sends);
        assert_eq!(part.mix.channel, MidiChannel::new(i as u8).unwrap());
        assert_eq!(part.mix.mode(), PartMode::Poly);
        // From a pool slot, as a library load leaves it.
        assert!(
            matches!(part.origin(), Origin::Slot { .. }),
            "Part {}",
            i + 1
        );
    }
}

#[test]
fn demo_part_unknown_sound_fails() {
    let sounds = demo_sounds();
    demo_fails(
        &demo_with(7, "part.2 = \"NO SUCH, POLY, CH 2\""),
        &sounds,
        7,
        "NO SUCH",
    );
    // A placeholder has no Sound to hold.
    let ph = run(&format!(
        "{}status = \"placeholder\"\n",
        BASE.replace("S9100002", "S9100004")
            .replace("TEST PAD\"", "LATER PAD\"")
    ))
    .unwrap();
    let all: Vec<_> = sounds.iter().cloned().chain(ph).collect();
    demo_fails(
        &demo_with(6, "part.1 = \"LATER PAD, POLY, CH 1\""),
        &all,
        6,
        "LATER PAD",
    );
    for (bad, what) in [
        ("part.2 = \"TEST TWO, POLY\"", "CH"),
        ("part.2 = \"TEST TWO, STEREO, CH 2\"", "POLY or MONO"),
        ("part.2 = \"TEST TWO, POLY, CH 17\"", "CH 1-16"),
        ("part.7 = \"TEST TWO, POLY, CH 2\"", "part.1-part.6"),
        ("part.1 = \"TEST TWO, POLY, CH 2\"", "part.1 twice"),
    ] {
        demo_fails(&demo_with(7, bad), &sounds, 7, what);
    }
    demo_fails(
        &demo_with(5, "fx.REVERB.KIND = \"ROOM\""),
        &sounds,
        5,
        "fx.REVERB.KIND",
    );
    demo_fails(
        &demo_with(5, "fx.REVERB.TYPE = \"CAVE\""),
        &sounds,
        5,
        "CAVE",
    );
    demo_fails(
        &demo_with(5, "fx.FILTER.CUTOFF = \"900\""),
        &sounds,
        5,
        "fx.FILTER",
    );
    demo_fails(&demo_with(4, "# no try"), &sounds, 1, "try");
}

#[test]
fn demo_part_private_sound_fails() {
    let mut sounds = demo_sounds();
    // A Source with a `from` line is a private port.
    let from = source::parse(
        &format!(
            "{}from = \"tx81z 0123abcd #1\"\n",
            BASE.replace("S9100002", "S9100090")
                .replace("TEST PAD\"", "FROM ONE\"")
        ),
        "ports.toml",
    )
    .unwrap();
    sounds.extend(from);
    demo_fails(
        &demo_with(7, "part.2 = \"FROM ONE, POLY, CH 2\""),
        &sounds,
        7,
        "private",
    );
}

#[test]
fn demo_id_outside_1_to_9_fails() {
    let sounds = demo_sounds();
    for bad in ["P0000000", "P0000010", "P0000099", "S9100001", "P1"] {
        demo_fails(
            &demo_with(2, &format!("id = \"{bad}\"")),
            &sounds,
            2,
            "P0000001-P0000009",
        );
    }
    // Two demos on one id: the second fails at its id.
    demo_fails(
        &format!("{DEMO}\n{}", DEMO.replace("REVERB ROOMS", "OTHER ROOMS")),
        &sounds,
        10,
        "P0000001",
    );
    run_demo(&demo_with(2, "id = \"P0000009\""), &sounds).unwrap();
}

#[test]
fn mono_part_mode_set() {
    let sounds = demo_sounds();
    // CH 7: no Part NEW leaves in place plays there.
    let p =
        decoded(&run_demo(&demo_with(7, "part.2 = \"TEST TWO, MONO, CH 7\""), &sounds).unwrap());
    let two = p.part(PartId::ALL[1]);
    assert_eq!(two.mix.mode(), PartMode::Mono);
    assert_eq!(two.mix.channel, MidiChannel::new(6).unwrap());
    assert_eq!(p.part(PartId::ALL[0]).mix.mode(), PartMode::Poly);
}

#[test]
fn manifest_lists_each_demo_with_its_trailer_crc() {
    let sounds = demo_sounds();
    let two = format!(
        "{DEMO}\n{}",
        DEMO.replace("P0000001", "P0000002")
            .replace("REVERB ROOMS", "REVERB BLOOM")
            .replace("\"ROOM\"", "\"BLOOM\"")
    );
    let demos = project::parse(&two).unwrap();
    let (files, entries) = build::demo_files(&demos, &sounds).unwrap();
    let (_, mut man) = build::files(&sounds, &STAMP).unwrap();
    man.projects = entries;
    let json = man.json();
    for (f, e) in files.iter().zip(&man.projects) {
        let crc = u32::from_le_bytes(f.1[f.1.len() - 4..].try_into().unwrap());
        assert_eq!(e.crc, crc, "{}", f.0);
        let line = format!(
            "{{\"id\": \"{}\", \"name\": \"{}\", \"crc\": \"{crc:08X}\"}}",
            &f.0[..8],
            e.name
        );
        assert!(json.contains(&line), "{line} in {json}");
    }
    assert!(json.contains("\"projects\": ["), "{json}");
    assert_ne!(man.projects[0].crc, man.projects[1].crc);
}

/// The spec's four demos (§ 5), each `hear` line a "what to try".
fn spec_demos() -> String {
    r#"[[project]]
id = "P0000001"
name = "REVERB ROOMS"
try = "Turn TYPE through QUAD, ROOM and HALL"
fx.REVERB.TYPE = "ROOM"
hear.REVERB.TYPE = "QUAD, HALL"
part.1 = "TEST PAD, POLY, CH 1"

[[project]]
id = "P0000002"
name = "REVERB BLOOM"
try = "Turn TYPE to REVERSE"
fx.REVERB.TYPE = "BLOOM"
hear.REVERB.TYPE = "REVERSE"
part.1 = "TEST PAD, POLY, CH 1"

[[project]]
id = "P0000003"
name = "REVERB GATE"
try = "Gated percussive tails"
fx.REVERB.TYPE = "GATE"
part.1 = "TEST PAD, POLY, CH 1"

[[project]]
id = "P0000004"
name = "CHORUS DELAY"
try = "CHORUS I, II and I+II; delay feedback"
fx.CHORUS.MODE = "JUNO_BOTH"
hear.CHORUS.MODE = "JUNO_I, JUNO_II"
part.1 = "TEST TWO, POLY, CH 1"
part.2 = "TEST TWO, MONO, CH 2"
"#
    .into()
}

#[test]
fn demo_render_plan_hears_every_effect() {
    use project::Effect;
    let sounds = demo_sounds();
    let demos = project::parse(&spec_demos()).unwrap();
    project::check(&demos, &sounds).unwrap();
    assert_eq!(
        project::coverage(&demos, &sounds).unwrap(),
        project::Coverage::default()
    );

    // Each setting (its own FX, then one per `hear` value) plays every
    // Part's stab and short, then the hats and the snare.
    let one = &demos[0];
    let settings = project::settings(one, &sounds).unwrap();
    assert_eq!(settings.len(), 3);
    assert_eq!(settings[0].heard, vec![Effect::Reverb(ReverbType::Room)]);
    assert_eq!(settings[1].heard, vec![Effect::Reverb(ReverbType::Quad)]);
    assert_eq!(settings[2].heard, vec![Effect::Reverb(ReverbType::Hall)]);
    let takes = demo::demo_takes(&demos[3]);
    assert_eq!(takes.len(), 2 * 2 + 2);
    assert!(takes.contains(&demo::DemoTake::Part(PartId::ALL[1], Script::Stab)));
    assert!(takes.contains(&demo::DemoTake::Part(PartId::ALL[1], Script::Short)));
    assert!(takes.contains(&demo::DemoTake::Hats));
    assert!(takes.contains(&demo::DemoTake::Snare));
    let four = project::settings(&demos[3], &sounds).unwrap();
    assert_eq!(
        four[0].heard,
        vec![Effect::Chorus(ChorusMode::JunoBoth), Effect::Delay]
    );

    // Without the `hear` lines, what goes unheard is named in full words.
    let bare: String = spec_demos()
        .lines()
        .filter(|l| !l.starts_with("hear."))
        .map(|l| format!("{l}\n"))
        .collect();
    let gaps = project::coverage(&project::parse(&bare).unwrap(), &sounds)
        .unwrap()
        .unheard;
    let words: Vec<String> = gaps.iter().map(|e| e.label()).collect();
    assert_eq!(
        words,
        [
            "REVERB QUAD",
            "REVERB HALL",
            "REVERB REVERSE",
            "CHORUS I",
            "CHORUS II"
        ]
    );
    // An effect nobody sends to is not heard, whatever its TYPE.
    let dry = demo_with(6, "part.1 = \"TEST TWO, POLY, CH 1\"");
    let d = project::parse(&dry.replace("part.2 = \"TEST TWO, POLY, CH 2\"", "")).unwrap();
    let s = project::settings(&d[0], &sounds).unwrap();
    assert!(
        !s[0].heard.contains(&Effect::Reverb(ReverbType::Room)),
        "{:?}",
        s[0].heard
    );
    // A `hear` value that is not one fails at its line.
    demo_fails(
        &format!("{DEMO}hear.REVERB.TYPE = \"QUAD, CAVE\"\n"),
        &sounds,
        8,
        "CAVE",
    );
}

#[test]
fn demo_renders_gate_and_sit_on_the_page() {
    let sounds = demo_sounds();
    let demos = project::parse(DEMO).unwrap();
    // A 50 ms Hann-windowed burst: smooth at both ends, as a stimulus is.
    let burst = |hz: f32| -> Vec<f32> {
        let n = 2_400;
        let mut x: Vec<f32> = (0..n)
            .map(|i| {
                let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos();
                0.25 * w * (std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin()
            })
            .collect();
        x.resize(24_000, 0.0);
        x
    };
    let stims = demo::Stims {
        hats: burst(5_000.0),
        snare: burst(200.0),
    };
    let r = demo::demo_gates(&demos[0], &sounds, &stims).unwrap();
    assert!(r.passes(), "{:#?}", r.gates);
    // Each Part's stab and short and the two stimuli, through its own FX.
    assert_eq!(r.renders.len(), 2 * 2 + 2);
    assert!(
        r.gates.iter().any(|g| g.check
            == demo::DemoCheck::Limiter(demo::DemoTake::Part(PartId::ALL[0], Script::Stab)))
    );
    let d = scratch_ledger("ledger-demo");
    assert!(
        page::write(
            &d,
            &[report(true, false)],
            &[],
            &[],
            std::slice::from_ref(&r),
            true
        )
        .unwrap()
    );
    let page = std::fs::read_to_string(d.join("listening.html")).unwrap();
    assert!(page.contains("<h2>DEMO PROJECTS</h2>"), "{page}");
    assert!(page.contains("Turn TYPE through QUAD, ROOM and HALL"));
    assert!(
        page.contains("PART 1 · TEST PAD (NEW) · POLY · CH 1"),
        "{page}"
    );
    assert!(
        page.contains("REVERB ROOM"),
        "the setting heard, in full words"
    );
    let wavs: Vec<_> = std::fs::read_dir(d.join("renders"))
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with("P0000001-"))
        .collect();
    assert_eq!(wavs.len(), 6, "{wavs:?}");
    let txt = std::fs::read_to_string(d.join("report.txt")).unwrap();
    assert!(txt.contains("P0000001 REVERB ROOMS  PASS"), "{txt}");

    // A failing project render keeps it off the page and fails the run.
    let mut bad = r.clone();
    bad.gates[0].verdict = Verdict::Fail;
    assert!(!page::write(&d, &[report(true, false)], &[], &[], &[bad], true).unwrap());
    let page = std::fs::read_to_string(d.join("listening.html")).unwrap();
    assert!(!page.contains("Turn TYPE through"), "{page}");
}

#[test]
fn a_part_on_a_channel_new_keeps_fails() {
    let sounds = demo_sounds();
    // Part 3 stays NEW's on CH 3: Part 2 there would stack with it.
    demo_fails(
        &demo_with(7, "part.2 = \"TEST TWO, MONO, CH 3\""),
        &sounds,
        7,
        "CH 3 is Part 3's",
    );
    // Naming Part 3 frees its channel: named Parts may layer.
    let three = format!(
        "{}\npart.3 = \"TEST PAD, POLY, CH 2\"\n",
        demo_with(7, "part.2 = \"TEST TWO, MONO, CH 3\"")
    );
    run_demo(&three, &sounds).unwrap();
}

#[test]
fn hear_values_are_ones_the_try_line_names() {
    let sounds = demo_sounds();
    demo_fails(
        &format!("{DEMO}hear.REVERB.TYPE = \"QUAD, BLOOM\"\n"),
        &sounds,
        8,
        "does not name BLOOM",
    );
    // A CHORUS MODE by its page name: JUNO_BOTH reads I+II.
    let chorus = DEMO.replace("Turn TYPE through QUAD, ROOM and HALL", "CHORUS I and II");
    run_demo(
        &format!("{chorus}hear.CHORUS.MODE = \"JUNO_I, JUNO_II\"\n"),
        &sounds,
    )
    .unwrap();
    demo_fails(
        &format!("{chorus}hear.CHORUS.MODE = \"JUNO_BOTH\"\n"),
        &sounds,
        8,
        "does not name I+II",
    );
}

/// `MIN_SEND` is the gain reaching an effect, past the send taper
/// (ADR 0278): a level of 0.31 feeds 0.096, under it; 0.32 feeds 0.102.
#[test]
fn a_send_under_a_tenth_is_not_heard() {
    use project::Effect;
    let fx = chimera_core::dsp::fx_bus::FxParams::DEFAULT;
    let reverb = |l: SendLevel| [SendLevel::OFF, SendLevel::OFF, l];
    assert_eq!(project::MIN_SEND, Gain::new(0.1));
    assert!(project::heard(&fx, reverb(SendLevel::new(0.31))).is_empty());
    assert_eq!(
        project::heard(&fx, reverb(SendLevel::new(0.32))),
        vec![Effect::Reverb(ReverbType::Quad)]
    );
    let mut off = fx;
    off.reverb.mix = 0.0;
    assert!(
        project::heard(&off, [0.5, 0.0, 0.5].map(SendLevel::new))
            .iter()
            .all(|e| !matches!(e, Effect::Reverb(_)))
    );
}

/// The delay's REV SEND counts by its gain too: 0.3 into the reverb is
/// not hearing it.
#[test]
fn a_rev_send_under_a_tenth_is_not_heard() {
    use project::Effect;
    let mut fx = chimera_core::dsp::fx_bus::FxParams::DEFAULT;
    let delay = [SendLevel::OFF, SendLevel::FULL, SendLevel::OFF];
    fx.delay.rev_send = SendLevel::new(0.3);
    assert_eq!(project::heard(&fx, delay), vec![Effect::Delay]);
    fx.delay.rev_send = SendLevel::new(0.4);
    assert!(project::heard(&fx, delay).contains(&Effect::Reverb(fx.reverb.kind)));
}

/// The factory's sends and REV SENDs sit on the knob's 1/128 grid
/// (ADR 0278: re-voiced by `SendLevel::from_gain`, never between steps).
#[test]
fn factory_sends_sit_on_the_grid() {
    let dir = std::path::Path::new(SOURCES);
    for s in build::sources(dir).unwrap() {
        if s.is_placeholder() || s.from.is_some() {
            continue;
        }
        for l in source::to_sound(&s).unwrap().params.out.sends {
            assert!(l.grid_step().is_some(), "{}: {l:?}", s.name.as_str());
        }
    }
    for d in build::demos(dir).unwrap() {
        for fx in std::iter::once(d.fx).chain(d.hear) {
            let l = fx.delay.rev_send;
            assert!(l.grid_step().is_some(), "{:?}: {l:?}", d.name);
        }
    }
}

#[test]
fn a_sound_already_in_the_pool_takes_no_new_slot() {
    let sounds = demo_sounds();
    let one = demo_with(7, "part.2 = \"TEST PAD, POLY, CH 2\"");
    let p = project::build(&project::parse(&one).unwrap()[0], &sounds).unwrap();
    let (new, _) = Project::boxed();
    // Both Parts share TEST PAD's one slot, found by its sound_crc.
    assert_eq!(p.pool().sound_count(), new.pool().sound_count() + 1);
    let slot = |i: usize| match p.part(PartId::ALL[i]).origin() {
        Origin::Slot { slot, .. } => slot,
        o => panic!("{o:?}"),
    };
    assert_eq!(slot(0), slot(1));
}

/// No reverb TYPE leaves a demo's clicks to the ear: REVERSE's and
/// GATE's edges ramp since private #499, so their takes are click-gated like ROOM's.
#[test]
fn reverse_and_gate_settings_are_click_gated() {
    let sounds = demo_sounds();
    let stims = demo::Stims {
        hats: vec![0.0; 4_800],
        snare: vec![0.0; 4_800],
    };
    for kind in ["REVERSE", "GATE", "ROOM"] {
        let text = demo_with(5, &format!("fx.REVERB.TYPE = \"{kind}\""));
        let d = &project::parse(&text).unwrap()[0];
        let heard = &project::settings(d, &sounds).unwrap()[0].heard;
        assert!(
            heard.iter().any(|e| e.label() == format!("REVERB {kind}")),
            "{kind}: {heard:?}"
        );
        let clicks: Vec<_> = demo::demo_gates(d, &sounds, &stims)
            .unwrap()
            .gates
            .into_iter()
            .filter(|g| matches!(g.check, demo::DemoCheck::Clicks(demo::DemoTake::Part(..))))
            .map(|g| g.verdict)
            .collect();
        assert!(!clicks.is_empty(), "{kind}");
        for v in clicks {
            assert!(!matches!(v, Verdict::Exempt(_)), "{kind}: {v:?}");
        }
    }
}

/// The spec's demos with P1 and P2 held.
fn held_demos() -> String {
    spec_demos()
        .replace(
            "name = \"REVERB ROOMS\"\n",
            "name = \"REVERB ROOMS\"\nheld = \"#499: HALL and BLOOM tails jump at block edges\"\n",
        )
        .replace(
            "name = \"REVERB BLOOM\"\n",
            "name = \"REVERB BLOOM\"\nheld = \"#499: HALL and BLOOM tails jump at block edges\"\n",
        )
}

/// A held demo is checked like any other but neither built, listed nor
/// rendered; what only it plays is pending, not unheard.
#[test]
fn held_demos_are_checked_not_built_and_their_effects_pend() {
    use project::Effect;
    let sounds = demo_sounds();
    let demos = project::parse(&held_demos()).unwrap();
    assert!(
        demos[0]
            .held
            .as_deref()
            .is_some_and(|h| h.starts_with("#499"))
    );
    assert!(demos[2].held.is_none());
    let (files, entries) = build::demo_files(&demos, &sounds).unwrap();
    let names: Vec<&str> = files.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(names, ["P0000003.A", "P0000004.A"]);
    let ids: Vec<String> = entries.iter().map(|e| e.id.stem()).collect();
    assert_eq!(ids, ["P0000003", "P0000004"]);

    // Still checked: a held demo's unknown Sound fails at its line.
    let bad = held_demos().replacen("part.1 = \"TEST PAD", "part.1 = \"NO SUCH", 1);
    let e = build::demo_files(&project::parse(&bad).unwrap(), &sounds).unwrap_err();
    assert!(e.contains("no Sound named NO SUCH"), "{e}");
    // An empty reason fails at its line.
    let e = project::parse(&held_demos().replacen(
        "held = \"#499: HALL and BLOOM tails jump at block edges\"",
        "held = \" \"",
        1,
    ))
    .unwrap_err();
    assert!(
        e.contains("projects.toml:4:") && e.contains("reason"),
        "{e}"
    );

    let cov = project::coverage(&demos, &sounds).unwrap();
    assert!(cov.unheard.is_empty(), "{cov:?}");
    assert_eq!(
        cov.pending_lines(),
        [
            "pending: REVERB QUAD (held: P0000001)",
            "pending: REVERB ROOM (held: P0000001)",
            "pending: REVERB HALL (held: P0000001)",
            "pending: REVERB BLOOM (held: P0000002)",
            "pending: REVERB REVERSE (held: P0000002)",
        ]
    );

    // Held or not, an effect no demo plays still fails.
    let no_bloom: String = held_demos()
        .split("[[project]]")
        .filter(|t| !t.contains("REVERB BLOOM"))
        .collect::<Vec<_>>()
        .join("[[project]]");
    let cov = project::coverage(&project::parse(&no_bloom).unwrap(), &sounds).unwrap();
    assert_eq!(
        cov.unheard,
        [
            Effect::Reverb(ReverbType::Bloom),
            Effect::Reverb(ReverbType::Reverse)
        ]
    );
    assert_eq!(cov.pending.len(), 3);

    // On the page and in report.txt: HELD with its reason, its pending
    // lines, and no render; the run passes.
    let cov = project::coverage(&demos, &sounds).unwrap();
    let held = demo::held_report(&demos[0], &sounds, &cov).unwrap();
    assert!(held.renders.is_empty() && held.gates.is_empty());
    let d = scratch_ledger("ledger-held");
    assert!(page::write(&d, &[report(true, false)], &[], &[], &[held], true).unwrap());
    let page = std::fs::read_to_string(d.join("listening.html")).unwrap();
    assert!(page.contains("<h2>DEMO PROJECTS</h2>"), "{page}");
    assert!(
        page.contains("REVERB ROOMS <span class=\"badge held\">HELD</span>"),
        "{page}"
    );
    assert!(page.contains("Held: #499: HALL and BLOOM tails jump at block edges"));
    assert!(page.contains("pending: REVERB HALL (held: P0000001)"));
    let txt = std::fs::read_to_string(d.join("report.txt")).unwrap();
    assert!(
        txt.contains(
            "P0000001 REVERB ROOMS  HELD (#499: HALL and BLOOM tails jump at block edges)"
        ),
        "{txt}"
    );
    assert!(
        txt.contains("pending: REVERB QUAD (held: P0000001)"),
        "{txt}"
    );
    assert!(txt.contains("1 demo projects: all pass (1 held)"), "{txt}");
    let wavs = std::fs::read_dir(d.join("renders"))
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with("P0000001-"))
        .count();
    assert_eq!(wavs, 0);
}

/// A demo's DRUM Part plays its Sound's kit, as a library load of the
/// Sound's file lands it: never INIT's kit under a factory kit's name.
#[test]
fn a_demo_drum_part_carries_its_kit() {
    use chimera_core::dsp::drum::types::Kit;
    let dir = std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tools/factory-sounds"
    ));
    let sounds = build::sources(dir).unwrap();
    let nimble = sounds.iter().find(|s| s.name.as_str() == "NIMBLE").unwrap();
    assert_ne!(nimble.kit, Kit::DEFAULT);
    let text = "[[project]]\nid = \"P0000001\"\nname = \"KITS\"\ntry = \"Play\"\npart.1 = \"NIMBLE, POLY, CH 1\"\n";
    let project = decoded(&run_demo(text, &sounds).unwrap());
    assert_eq!(project.part(PartId::ALL[0]).sound.name.as_str(), "NIMBLE");
    assert!(
        *project.kit(PartId::ALL[0]) == nimble.kit,
        "INIT's kit, not NIMBLE's"
    );
}
