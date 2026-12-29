# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

# Justfile for Chimera

# The bench's builds, an area each (all of it no longer fits FLASH), and
# the filter probes `chimera-tools loop-count` counts. Each is built with
# `--no-default-features` (the `bench` feature brings back all of the
# shipping set but the console's `put`; so does `filter-probes`). Every
# firmware build has bank 2 (ADR 0194): TAPE, the reverb, VA's MOD path
# (ADR 0163, 0174) and the bench itself play from it, and Gate 3 found
# bank 2 never slower (ADR 0142). A bench run needs its build's .bk2
# installed. `bench-stress,orbit` is out: it fails the stack check
# (private #656).
bench_sets := "fault-inject bench-algo bench-algo,master-tape bench-routing bench-memory bench-stress bench-orbit bench-tape bench-prism filter-probes"
bench_all := "bench-algo,bench-routing,bench-memory,bench-stress,bench-orbit,bench-prism"
# Where cargo builds: the checks read the ELF from there, not a fixed
# target/ (private #379).
target_dir := env_var_or_default("CARGO_TARGET_DIR", "target")
# The firmware's release build (add features) and the ELF it links.
fw_build := "cargo build --release -p chimera-stm32 --target thumbv7em-none-eabihf"
elf := target_dir + "/thumbv7em-none-eabihf/release/chimera-stm32"
# The repo's check tools (chimera-tools/src/main.rs has the list).
tools := "cargo run -q -p chimera-tools --"
# The host crates `test`, `check-host` and clippy cover.
host_crates := "-p chimera-core -p chimera-engine -p chimera-image -p chimera-midi -p chimera-hal -p chimera-waves -p chimera-fat -p chimera-theory -p chimera-flasher -p chimera-utils -p chimera-circuits"
# nm's hex addresses as numbers in any awk (macOS's and mawk have neither
# gawk's hex reader nor hex constants): `hex($1)`, `hex("08100000")`.
awk_hex := 'function hex(digits,  n, i) { n = 0; digits = tolower(digits); for (i = 1; i <= length(digits); i++) n = n * 16 + index("0123456789abcdef", substr(digits, i, 1)) - 1; return n }'

# Build desktop simulator
desktop:
    cargo run -p chimera-desktop --bin chimera-desktop

# The browser editor (chimera-releases' editor/) against the simulator: the
# sim, and its console on ws://127.0.0.1:7342
editor-sim:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build -q --profile utils -p chimera-utils
    {{utils}} ed-bridge &
    bridge=$!
    # cargo run's child is the bridge: take both, never the whole group.
    trap 'pkill -P $bridge || true; kill $bridge 2>/dev/null || true' EXIT
    cargo run -p chimera-desktop --bin chimera-desktop

# The editor kit (ADR 0322): what chimera-releases' editor builds and tests
# against, into target/editor-kit/<version>/ for its editor/kit/<version>/.
# The unit's protocol text (`ed describe` of every engine, MIXER, SETTINGS,
# MAP and ORBIT; each engine's INIT panels; the engines; a Part refusal),
# held current by chimera-core's fixture tests first (`BLESS=1` rewrites
# them), screen.wasm (`editor-screen`), tape.wasm (`editor-tape`) and its
# reference set (`editor-tape-refs`), the factory sources' CRCs and names
# (factory-tapes.txt); KIT stamps the version and the commit.
# `just editor-kit 0.4`
editor-kit version:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo test -q -p chimera-core --test console_ed_test --test console_ed_engines_test --test console_ed_map_test --test console_ed_mixer_test --test console_ed_orbit_test --test console_ed_settings_test -- fixture
    out=target/editor-kit/{{version}}
    rm -rf "$out"
    mkdir -p "$out/fixtures"
    cp chimera-core/tests/fixtures/editor/*.txt "$out/fixtures/"
    just editor-screen "$out/screen.wasm"
    just editor-tape "$out/tape.wasm"
    just editor-tape-refs "$out/tape"
    # The factory set's sources, `<CRC> <NAME>` a line, then `END <count>`:
    # TAPE IMPORT shows them on the card by name and never offers to delete
    # one; a list cut short has no such end, and it then offers none.
    sed -n 's/^{"name": "\([^"]*\)", "crc": "\([0-9A-F]\{8\}\)".*/\2 \1/p' tools/factory-tapes/manifest-v1.json > "$out/factory-tapes.txt"
    count=$(wc -l < "$out/factory-tapes.txt")
    [ "$count" -gt 0 ] && [ "$count" = "$(grep -c '"crc"' tools/factory-tapes/manifest-v1.json)" ] || { echo "factory-tapes.txt: not every source of manifest-v1.json" >&2; exit 1; }
    echo "END $count" >> "$out/factory-tapes.txt"
    rev=$(git rev-parse --short=9 HEAD)
    if ! git diff --quiet HEAD; then rev="$rev-dirty"; fi
    printf 'chimera %s\nfirmware %s\n' "{{version}}" "$rev" > "$out/KIT"
    echo "editor kit: $out"

# The editor's glyphs: chimera-screen (the firmware's Renderer) for wasm32
# into `out`, as `_editor-wasm` builds it.
editor-screen out="target/editor-kit/screen.wasm": (_editor-wasm "chimera-screen" out)

# The editor's TAPE import: chimera-tape-wasm (`chimera-import tape`'s own
# converter) for wasm32 into `out`, as `_editor-wasm` builds it.
editor-tape out="target/editor-kit/tape.wasm": (_editor-wasm "chimera-tape-wasm" out)

# The TAPE import's reference set into `out`: tape-refs' WAVs and cases.txt,
# and each case's .SRC as `chimera-import tape` writes it (`just tape`'s own
# binary) from the case's frames alone, each on a card of its own under
# target/tape-refs-cards. The editor's tape.check.js holds tape.wasm to them.
editor-tape-refs out="target/editor-kit/tape":
    #!/usr/bin/env bash
    set -euo pipefail
    out="{{out}}"
    cards=target/tape-refs-cards
    rm -rf "$out" "$cards"
    mkdir -p "$out" "$cards"
    cargo run -q -p chimera-tape-wasm --bin tape-refs -- "$out"
    cargo build -q -p chimera-desktop --bin chimera-import
    while read -r case from to flags; do
        mkdir -p "$cards/$case"
        IFS="|" read -ra argv <<< "$flags"
        file=$(CHIMERA_CARD="$cards/$case" "{{target_dir}}/debug/chimera-import" tape "$out/cli/$case.wav" "${argv[@]}" | sed -n 's/^FILE *//p')
        cp "$cards/$case$file" "$out/$case.SRC"
        chmod u+w "$out/$case.SRC"
    done < "$out/cases.txt"
    rm -r "$out/cli"
    echo "tape refs: $(wc -l < "$out/cases.txt") cases in $out"

# A crate for wasm32 into `out`. Stripped, then wasm-opt'd by the one whose
# sha256 is the pinned release binary's (`just editor-wasm-opt`'s, else one
# on PATH; any other is not run, and without it nothing is built: every
# kit's wasm is the same build); each size printed, and checked for build
# paths. Its own target dir (target-wasm): the host's builds aren't touched.
_editor-wasm crate out:
    #!/usr/bin/env bash
    set -euo pipefail
    export CARGO_TARGET_DIR=target-wasm
    # Public (the editor kit): panics carry no file, line or column, and no
    # local path is left in it (check-bin-paths below).
    T=wasm32-unknown-unknown
    cargo_home="${CARGO_HOME:-$HOME/.cargo}"
    flags="['-Zlocation-detail=none','--remap-path-prefix=$HOME=/build/hm','--remap-path-prefix=$cargo_home=/build/cargo','--remap-path-prefix=$PWD=/build/chimera']"
    cargo build -q -p {{crate}} --lib --target $T --profile wasm --config "target.$T.rustflags=$flags"
    out="{{out}}"
    name="$(basename "$out")"
    mkdir -p "$(dirname "$out")"
    cp "target-wasm/wasm32-unknown-unknown/wasm/$(echo {{crate}} | tr - _).wasm" "$out"
    size() { echo "$name $1: $(($(wc -c < "$out"))) bytes, $(($(gzip -9c "$out" | wc -c))) gzipped"; }
    size built
    bin="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin"
    "$bin/llvm-strip" "$out"
    size stripped
    # binaryen version_119's wasm-opt, as editor-wasm-opt unpacks it.
    pinned=f661d2bb96cfc3e399dd3513c1efb674c820bb5a5a70edf0b4e5a029065c45c2
    opt=""
    for c in tools/binaryen/wasm-opt "$(command -v wasm-opt || true)"; do
        if [ -n "$c" ] && [ -x "$c" ]; then
            if [ "$(sha256sum "$c" | cut -d' ' -f1)" = "$pinned" ]; then
                opt="$c"
                break
            fi
            echo "$name: $c is not the pinned wasm-opt (sha256), not run"
        fi
    done
    if [ -n "$opt" ]; then
        BINARYEN_CORES=10 "$opt" -Oz --all-features "$out" -o "$out"
        size wasm-opt
    else
        echo "$name: no pinned wasm-opt: \`just editor-wasm-opt\` fetches it" >&2
        exit 1
    fi
    just check-bin-paths "$out"

# binaryen's wasm-opt for the editor's wasm, pinned, into tools/binaryen/ (gitignored):
# the release's static binary alone, its tarball's sha256 and its own checked.
editor-wasm-opt:
    #!/usr/bin/env bash
    set -euo pipefail
    v=version_119
    sum=716bcf9f5f36a6f466239fbb09a925eeaf54c46411ccefac979ec649e7c06d2d
    dir=tools/binaryen
    mkdir -p "$dir"
    tmp="$(mktemp -d)"
    trap 'rm -r "$tmp"' EXIT
    curl -sSfL -o "$tmp/b.tar.gz" "https://github.com/WebAssembly/binaryen/releases/download/$v/binaryen-$v-x86_64-linux.tar.gz"
    echo "$sum  $tmp/b.tar.gz" | sha256sum -c --quiet
    tar xzf "$tmp/b.tar.gz" -C "$tmp" "binaryen-$v/bin/wasm-opt"
    echo "f661d2bb96cfc3e399dd3513c1efb674c820bb5a5a70edf0b4e5a029065c45c2  $tmp/binaryen-$v/bin/wasm-opt" | sha256sum -c --quiet
    mv "$tmp/binaryen-$v/bin/wasm-opt" "$dir/wasm-opt"
    "$dir/wasm-opt" --version

# TAPE's listening rig (spec § 9): each model on each source into
# target/listen/ (WAVs, report.txt, and index.html once every render passes
# QA). `just tape-listen loop --src chimera --src <file.wav>`; a bare file
# name is looked for in $CHIMERA_TAPES_SRC (~/chimera-tapes-src)
tape-listen *args:
    cargo run -q -p chimera-desktop --bin tape-listen -- {{args}}

# Streamed PLAY's desktop QA (slice 1 § 10.5): every factory bed in
# target/tapes-v1/ (`just factory-tapes` first), ONE and LOOP, read through
# the card model at m1, slow and m1 with a fault, judged by the click rule;
# then six voices admission takes, one at inc 2, on a 28 s bed with every
# read at slow's 19.6 ms ceiling: drop-outs that must all be fades.
# `just stream-qa <dir>` also writes RAIN, TRON BOWED and PAD CHORD's LOOPs
# there as WAVs.
stream-qa dir="":
    STREAM_QA_WAVS="{{dir}}" cargo test -q -p chimera-desktop --test stream_qa -- --ignored --nocapture

# A WAV to a TAPE source (spec § 6), sealed in the desktop sim's card
# (CHIMERA_CARD, else chimera-card/), never the unit's:
# `just tape take.wav [--rate 24k] [--root C3] [--transwave <cycle> [--top 1024] [--frames 32]]
# [--name CHOIR] [--channel mix|L|R]`. `just put-tape <file>` sends it to the unit.
[positional-arguments]
tape file *args:
    #!/usr/bin/env bash
    set -euo pipefail
    shift
    cargo run -q -p chimera-desktop --bin chimera-import -- tape "{{ if file =~ '^/' { file } else { invocation_directory() / file } }}" "$@"

# A TX81Z bank's voices to private port Sources (showcase spec § 6):
# `just import-tx <bank.syx> [--voices 1,4,9-12] [--out DIR] [--force]` writes
# <voice>.toml and import-report.txt into DIR (default $CHIMERA_TX_PORTS,
# ledgers/showcase-private/ports/), never a Yamaha voice name. Refuses a
# DIR inside a git work tree unless git ignores it, and an existing
# <voice>.toml without --force.
[positional-arguments]
import-tx bank *args:
    #!/usr/bin/env bash
    set -euo pipefail
    shift
    cargo run -q -p chimera-desktop --bin chimera-import -- tx "{{ if bank =~ '^/' { bank } else { invocation_directory() / bank } }}" "$@"

# The TAPE factory set (spec § 7) into target/tapes-v1/: every .SRC, the
# factory TAPE Sounds (S9000001.A …), manifest.json and cc0-originals.zip
# (each original with its licence). CC0 originals come from
# $CHIMERA_TAPES_SRC (~/chimera-tapes-src); nothing here writes a card.
# `just factory-tapes qa [--wav <dir>]` plays each source through every
# machine and checks each render.
factory-tapes *args:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo run -q --release -p chimera-desktop --bin factory-tapes -- {{args}}
    if [ -z "{{args}}" ]; then
        cd target/tapes-v1
        rm -f cc0-originals.zip
        zip -qrX cc0-originals.zip cc0-originals
        rm -r cc0-originals
    fi

# The public factory Sounds (spec § 3, ADR 0134): tools/factory-sounds/'s
# Sources parsed, checked (ids, names, descriptions, routes) and built
# through the firmware's encoder into target/factory-sounds/public/
# (CHIMERA/SOUNDS/S91xxxxx.A, the demo projects from projects.toml as
# CHIMERA/PROJECTS/P000000n.A, and manifest.json). Refuses a port Source.
# `just factory-sounds fmt` writes each value's display comment.
# `--private` (with build, fmt or qa) also reads the TX81Z ports in
# $CHIMERA_TX_PORTS (default ledgers/showcase-private/ports/, never the
# repo): built into target/factory-sounds/private/ only; qa pages them in
# showcase-private/qa/, never the published showcase/.
factory-sounds *args:
    cargo run -q --release -p chimera-desktop --bin factory-sounds -- {{args}}

# The TAPE sources onto the unit's card: each through `put` (ADR 0106; a
# re-run answers OK PRESENT for each). `dir` is `just factory-tapes`'
# output, or a downloaded `tapes-vN` release. Sources only: the factory
# TAPE Sounds (S9xxxxxx.A) ride in factory-v1.zip with the others, for
# the FACTORY tab (`just release`).
put-factory-tapes dir="target/tapes-v1":
    #!/usr/bin/env bash
    set -euo pipefail
    shopt -s nullglob
    srcs=("{{dir}}"/*.SRC)
    [ ${#srcs[@]} -gt 0 ] || { echo "no .SRC in {{dir}}: just factory-tapes" >&2; exit 1; }
    for f in "${srcs[@]}"; do {{tools}} usb put "$f" /CHIMERA/TAPES/; done

# The public factory set onto the unit's card over USB: each Sound with
# `--over` (a re-run replaces it), each demo project as the unit saves one
# (`put` takes no `--over` for projects; it saves a new generation). Older
# alpha firmware saved user projects from P0000001, and the demos land on
# P0000001-P0000009, so this refuses, naming them, if any of those is on
# the card, unless `--replace-demos`. `just factory-sounds` builds `dir`.
# A card without PROJECTS lists nothing. CHIMERA_USB_CMD overrides the
# console command (chimera-tools/src/recipe_tests.rs stubs it); CHIMERA_USB
# still picks the port, as everywhere.
put-factory-sounds dir="target/factory-sounds/public" *flags:
    #!/usr/bin/env bash
    set -euo pipefail
    shopt -s nullglob
    USB=${CHIMERA_USB_CMD:-"{{tools}} usb"}
    replace=0
    for f in {{flags}}; do
        case $f in --replace-demos) replace=1;; *) echo "unknown flag $f" >&2; exit 1;; esac
    done
    sounds=("{{dir}}"/CHIMERA/SOUNDS/*.A); projects=("{{dir}}"/CHIMERA/PROJECTS/*.A)
    [ ${#sounds[@]} -gt 0 ] && [ ${#projects[@]} -gt 0 ] || { echo "no factory set in {{dir}}: just factory-sounds" >&2; exit 1; }
    listing=$($USB ls 2>&1) || case $listing in
        *"FILE NOT FOUND"*) listing="";;
        *) printf '%s\n' "$listing" >&2; exit 1;;
    esac
    taken=$(printf '%s\n' "$listing" | grep -E '^P000000[1-9]\.[AB] ' | cut -d' ' -f1 | cut -d. -f1 | sort -u | tr '\n' ' ' || true)
    if [ -n "$taken" ] && [ $replace = 0 ]; then
        echo "the card already has projects ${taken}: the demos would replace them." >&2
        echo "back them up (get), or pass --replace-demos to overwrite them." >&2
        exit 1
    fi
    for f in "${sounds[@]}"; do $USB put "$f" /CHIMERA/SOUNDS/"$(basename "$f")" --over; done
    for f in "${projects[@]}"; do $USB put "$f" /CHIMERA/PROJECTS/"$(basename "$f")"; done

# Build STM32 firmware (release): target/chimera.bin and .bk2
firmware:
    just _fw target/chimera

# Build STM32 firmware with ORBIT (release): target/chimera-orbit.bin and .bk2
firmware-orbit:
    just _fw target/chimera-orbit --features orbit

# ORBIT with usb-device writing the configuration (`usb-config-writer`),
# the fallback if the class's static (ADR 0260) fails on a host:
# target/chimera-orbit-writer.bin and .bk2.
firmware-orbit-writer:
    just _fw target/chimera-orbit-writer --features orbit,usb-config-writer

# Hardware Gate 2's power-pull aid (`bank2-gate`): the install holds 3 s at
# each phase for a hand to pull the power, and the console takes `bank2
# erase`; and the slot gates' (ADR 0272): `bank2 slot-poke`, `erase slots`,
# `ecc-tear`, `ecc-read <addr>` and `pull erase-s4|erase-s6|tag-mixer|tag-edit`. target/chimera-gate.bin and .bk2. Never flashed by a recipe, never
# released: every other .bin is refused if it holds the aid.
firmware-gate:
    just _fw target/chimera-gate --features bank2-gate

utils := "cargo run -q --profile utils -p chimera-utils --"

# SMART EQ's A/B (ADR 0296): a MODAL pad over a bass, the 250 Hz - 2 kHz
# overlap off and at AMOUNT 64 and 127, and the pad's cut through its ring.
smart-eq-ab:
    {{utils}} smart-eq-ab

# The manual's screenshots: each screen of JOBS.json (`SCREEN_DUMP`'s PPMs)
# into OUTDIR with numbered markers, the lists to fill in on stdout.
# chimera-utils/README.md has the jobs' format.
annotate-shots jobs outdir:
    {{utils}} annotate-shots {{jobs}} {{outdir}}

# The NRPN guide page (private #926) and its JSON (private #983), from the chart the firmware answers with.
nrpn-guide:
    {{utils}} nrpn-guide > docs/guide/NRPN.md
    {{utils}} nrpn-json > docs/guide/NRPN.json

# The factory controller maps, one an engine (ADR 0323), from the param
# tables: their card files into DIR/CHIMERA/MAPS (the factory pack's), or
# `--tables` for docs/guide/MIDI.md's factory map section.
engine-maps dir="target/factory-maps":
    {{utils}} engine-maps {{dir}}

# A release firmware build, split into <out>.bin and <out>.bk2.
_fw out *flags:
    {{fw_build}} {{flags}}
    just bank2-split {{elf}} {{out}}

# The ELF's two banks: <out>.bin (bank 1, never .bank2) and <out>.bk2. Every
# firmware build has bank 2 (ADR 0194): an empty .bank2 fails.
bank2-split elf out:
    #!/usr/bin/env bash
    set -euo pipefail
    rust-objcopy -R .bank2 -O binary {{elf}} {{out}}.bin
    just check-bin-size {{out}}.bin
    if [ "$(basename {{out}})" != chimera-gate ]; then just check-no-gate {{out}}.bin; fi
    rm -f {{out}}.bk2
    sections=$(rust-objdump -h {{elf}})
    if awk '$2 == ".bank2" && $3 != "00000000" { f = 1 } END { exit !f }' <<< "$sections"; then
        pkg=$(cargo pkgid -p chimera-stm32)
        hash=$(git rev-parse --short=8 HEAD)
        ver="${pkg##*[#@]} $hash"
        rust-objcopy -j .bank2 -O binary {{elf}} {{out}}.bk2
        {{utils}} door-check {{elf}}
        just check-door-placed {{elf}}
        just check-itcm {{elf}}
        {{utils}} bank2-seal {{elf}} {{out}}.bin {{out}}.bk2 --version "$ver"
        just check-slots {{elf}} {{out}}.bk2
        just check-bin-paths {{out}}.bk2
    else
        echo "{{elf}} has no bank 2 (ADR 0194)" >&2; exit 1
    fi

# Release binaries: the shipping firmware and its ORBIT variant with every build
# path remapped (private #413), so no home directory, user name or registry path
# survives in the .bin. `--config` arrays append to .cargo/config.toml's
# target rustflags (RUSTFLAGS would replace them).
# Panics carry no locations (.cargo/config.toml), and tools/rustc-one-metadata
# keeps the host out of symbol names (ADR 0388): one commit, one image, any host.
# Output: target/release-bin/chimera{,-orbit}.{bin,bk2}
release-bin:
    #!/usr/bin/env bash
    set -euo pipefail
    export RUSTC_WRAPPER="$PWD/tools/rustc-one-metadata"
    T=thumbv7em-none-eabihf
    cargo_home="${CARGO_HOME:-$HOME/.cargo}"
    # Cargo can't see the wrapper; the cfg it can, so crates built without
    # it, or by an older one (an old target dir, a CI cache), are never
    # reused. Bump the cfg's version whenever the wrapper changes.
    flags="['--cfg=one_metadata_v1','--remap-path-prefix=$HOME=/build/hm','--remap-path-prefix=$cargo_home=/build/cargo','--remap-path-prefix=$PWD=/build/chimera']"
    mkdir -p target/release-bin
    for v in "" orbit; do
        if [ -n "$v" ]; then f="--features $v"; out=chimera-orbit; else f=""; out=chimera; fi
        cargo build --release -p chimera-stm32 --target $T $f --config "target.$T.rustflags=$flags"
        just bank2-split "{{target_dir}}/$T/release/chimera-stm32" target/release-bin/$out
        just check-bin-paths target/release-bin/$out.bin
        just check-no-gate target/release-bin/$out.bin
    done

# A .bin holding the power-pull aid (`bank2-gate`: its markers, the slot
# commands' among them, or its PULL NOW) never ships.
# VA's MOD path (ADR 0163), the LFO page's raster (ADR 0177) and PIT's
# tuner (ADR 0201), the delay's TAPE loop and the chorus's (ADR 0213), and TAPE's UI door entries and STRETCH GRAIN's note-on
# (its own-period search inlined there, ADR 0204) are all
# bank 2's on a bank-2 build: a `bank2.x` glob that misses a new door entry
# or run leaves it silently in bank 1. ORBIT's runner and pages (ADR 0208)
# too, on a build that links them; and the NRPN address space (ADR 0216)
# once anything links it. The map's codec (MidiDoor) always, and the
# console's `ed` (EdDoor, ADR 0251). Bank 2 runs to 0x08200000; nothing
# checked may sit in a slot's 1 KB reserve or its end marker (ADR 0272).
check-door-placed elf:
    #!/usr/bin/env bash
    set -euo pipefail
    syms=$(rust-nm -C {{elf}})
    # One list, never empty when expanded: stock macOS bash 3.2 calls an
    # empty array unbound under `set -u`.
    pats=()
    if grep -q 'chimera_engine::orbit::door::' <<< "$syms"; then pats+=('chimera_engine::orbit::door::' 'ui::orbit::raster::' 'ui::orbit::draw::cell_text$' 'ui::orbit::draw::viz_key$'); fi
    # A text symbol: a gate on any symbol also trips on rodata alone.
    if grep -qE ' [tT] .*chimera_engine::nrpn::' <<< "$syms"; then pats+=('chimera_engine::nrpn::'); fi
    # USB audio's stream (ADR 0248), where `usb-audio` links it (every
    # shipping build, ADR 0256): whatever of it the inliner leaves out of
    # USB MIDI's door poll.
    if grep -qE ' [tT] .*(usb_audio::door::|chimera_midi::uac::)' <<< "$syms"; then pats+=('(usb_audio::door::|chimera_midi::uac::)'); fi
    # The pipe's layers inline into `DinPipe::feed`; any left out of line
    # are checked too.
    if grep -q 'midi_in::DinPipe' <<< "$syms"; then
        pats+=('midi_in::DinPipe>::door_feed$' 'midi_in::DinPipe>::door_idle$' 'midi_in::DinPipe>::')
        for p in 'midi_in::Counted' 'chimera_midi::stream::' 'chimera_midi::ctl::' 'chimera_midi::sense::' 'chimera_midi::sysex::'; do
            if grep -qE " [tT] .*$p" <<< "$syms"; then pats+=("$p"); fi
        done
    fi
    # The MIDI UI's door entries always link; whatever of `ui::midi` the
    # inliner leaves out of them is checked too, and MIDI MAP's entries
    # (`hear_in`, `map_in`) where `midi-map` links them.
    pats+=('ui::UiState>::hand_in$')
    for p in 'ui::midi::' 'ui::pointing::' 'ui::UiState>::hear_in$' 'ui::UiState>::map_in$' 'ui::UiState>::focus_note$' 'ui::UiState>::out_in$' 'chimera_midi::take::' 'chimera_midi::law::' 'chimera_midi::rel::' 'chimera_midi::learn::' 'chimera_midi::out::'; do
        if grep -qE " [tT] .*$p" <<< "$syms"; then pats+=("$p"); fi
    done
    # DRUM's voice groups (ADR 0280): the door's entry always links, the
    # count where the inliner leaves it out of them.
    pats+=('ui::kit_groups::')
    if grep -qE ' [tT] .*drum::groups::' <<< "$syms"; then pats+=('drum::groups::'); fi
    # MAX VOICES and RESERVE (ADR 0281): the door's entry; and what the
    # linker script pins beside it, where it has a symbol of its own (the
    # toast check's instance, the rule when not inlined).
    pats+=('ui::part_voices::')
    # SMART EQ's band (ADR 0296): the door's entry.
    pats+=('ui::smart_eq::')
    if grep -qE ' [tT] .*ToastTimer>::shows' <<< "$syms"; then pats+=('ToastTimer>::shows'); fi
    if grep -qE ' [tT] .*Shares>::refusal' <<< "$syms"; then pats+=('Shares>::refusal'); fi
    for pat in "${pats[@]}" 'midi_map::codec::' 'va::osc::door::' 'va::osc::solo::' 'modal::body::Body>::glide$' 'modal::sympathetic::(add_gliding|peak_of|drive)$' 'modal::live::' 'part_eq::dsp::' 'va::lbfm::render_loop' 'VaEngine>::render_loopfm' 'chimera_engine::lfo_glyph::draw::' 'voice_fx::fuzz::Fuzz' 'voice_fx::look::render' 'filter::clean::Clean>::fed$' 'filter::dirty::Dirty>::fed$' 'filter::ladder::Ladder>::fed$' 'filter::k2040::K2040>::fed::' 'filter::sem::kern::' 'ui::jog::Jog>::pass' 'va::noise::kern::' 'dsp::delay::grain::' 'dsp::delay::tape::' 'dsp::chorus::kern::' 'dsp::grain::core::' 'voice::gate::kern::' 'voice::depth::kern::' 'dsp::modal::kern::' 'dsp::modal::bowed::render_bowed$' 'StringVoice>::render$' 'StringVoice>::colour$' 'algo::engine::kern::' 'va::render::kern::' 'VaEngine>::render_(mix|sync|soft_sync|ring|xor|bits|am|max|fm|phase)$' 'algo::kernel::Kernel>::render_ops::' 'ui::pit_tuner::calc::' 'ui::walk::machine_edit_in' 'ui::walk::tape_note_in' 'ui::walk::tape_held_in' 'ui::walk::tape_fmt_in' 'ui::walk::law_text_in' 'ui::walk::delay_note_in' 'ui::walk::readout_word_in' 'ui::walk::tape_writes_in' 'ui::walk::band_note_in' 'stretch::grain::Grains>::on' 'randomize::kern::' 'console::ed::' 'ui::notes::' 'part_peaks::kern::' 'ui::part_meter::' 'rev::duck::run' 'comp_key::kern::' 'Instrument>::clear_avail_in$' 'Instrument>::admit_sym_in$' 'Instrument>::strike_ready_in$' 'Instrument>::ringing_kits_in$' 'Instrument>::passing_in$' 'Instrument>::open_block_in$' 'modulator::func::kern::' 'drum::nimble::' 'dsp::prism::(kern|tone|env|lfo|svf|strike|period|ifft)::' 'dsp::prism::params::settings$' 'ui::prism::'; do
        grep -E " [tT] .*$pat" <<< "$syms" | awk -v pat="$pat" '{{awk_hex}} { n++; a = hex($1); o = (a - hex("08100000")) % hex("40000"); if (a < hex("08100000") || a >= hex("08200000")) { print "not in bank 2: " $0 > "/dev/stderr"; bad = 1 } else if (a - hex("08100000") >= hex("80000") && (o < hex("400") || o >= hex("3FFE0"))) { print "in a slot reserve or end marker: " $0 > "/dev/stderr"; bad = 1 } } END { if (!n) print pat ": nothing linked" > "/dev/stderr"; exit bad || !n }'
    done
    # So is the self-update (ADR 0344), its checks, handoff and status lines:
    # each module links wherever `put` does (`card-put`; no bench build).
    if grep -qE ' [tT] .*console::put::' <<< "$syms"; then
        for mod in 'console::selfupdate::' 'chimera_board::selfupdate::'; do
            awk -v mod="$mod" '{{awk_hex}} $2 ~ /^[tT]$/ && index($0, mod) { n++; a = hex($1); if (a < hex("08180400") || a >= hex("081BFFE0")) { print "self-update outside the S4 group: " $0 > "/dev/stderr"; bad = 1 } } END { if (!n) print mod ": nothing linked" > "/dev/stderr"; exit bad || !n }' <<< "$syms"
        done
    fi
    # ed is pinned to the S4 group (ADR 0272), not anywhere in bank 2.
    grep -E ' [tT] .*console::ed::' <<< "$syms" | awk '{{awk_hex}} { a = hex($1); if (a < hex("08180400") || a >= hex("081BFFE0")) { print "ed outside the S4 group: " $0 > "/dev/stderr"; bad = 1 } } END { exit bad }'
    # So is MIDI MAP's pointing, where `midi-map` links it (ADR 0288).
    awk '{{awk_hex}} / [tT] .*ui::pointing::/ { a = hex($1); if (a < hex("08180400") || a >= hex("081BFFE0")) { print "pointing outside the S4 group: " $0 > "/dev/stderr"; bad = 1 } } END { exit bad }' <<< "$syms"
    # So are VA's solos and their table (ADR 0283).
    grep -E ' [tT] .*va::osc::solo::' <<< "$syms" | awk '{{awk_hex}} { a = hex($1); if (a < hex("08180400") || a >= hex("081BFFE0")) { print "VA solo outside the S4 group: " $0 > "/dev/stderr"; bad = 1 } } END { exit bad }'
    # So are MODAL's gliding BODY, COUPLE and HALO (ADR 0360).
    grep -E ' [tT] .*(modal::body::Body>::glide|modal::sympathetic::(add_gliding|peak_of|drive)|modal::live::Live>::turn)$' <<< "$syms" | awk '{{awk_hex}} { n++; a = hex($1); if (a < hex("08180400") || a >= hex("081BFFE0")) { print "MODAL glide outside the S4 group: " $0 > "/dev/stderr"; bad = 1 } } END { if (n != 5) print "MODAL glide: want five, linked " n > "/dev/stderr"; exit bad || n != 5 }'
    # So is the Parts' EQ's block (ADR 0284).
    grep -E ' [tT] .*part_eq::dsp::' <<< "$syms" | awk '{{awk_hex}} { a = hex($1); if (a < hex("08180400") || a >= hex("081BFFE0")) { print "part EQ outside the S4 group: " $0 > "/dev/stderr"; bad = 1 } } END { exit bad }'
    # So are 0.4's tester cells' words (ADR 0292), PRT's meters (ADR 0293),
    # the reverb's duck (ADR 0295) and SOURCE's walk (ADR 0350).
    grep -E ' [tT] .*(ui::notes::|part_peaks::kern::|ui::part_meter::|rev::duck::|SourceCell>::walk$)' <<< "$syms" | awk '{{awk_hex}} { a = hex($1); if (a < hex("08180400") || a >= hex("081BFFE0")) { print "tester work outside the S4 group: " $0 > "/dev/stderr"; bad = 1 } } END { exit bad }'
    # So is batch E's SYMP pacing and DRUM bills (ADR 0320).
    grep -E ' [tT] .*Instrument>::(clear_avail_in|admit_sym_in|strike_ready_in|passing_in|ringing_kits_in)$' <<< "$syms" | awk '{{awk_hex}} { n++; a = hex($1); if (a < hex("08180400") || a >= hex("081BFFE0")) { print "sym_admit outside the S4 group: " $0 > "/dev/stderr"; bad = 1 } } END { if (!n) print "sym_admit: nothing linked" > "/dev/stderr"; exit bad || !n }'
    # So is the compressor's KEY (ADR 0303).
    grep -E ' [tT] .*comp_key::kern::' <<< "$syms" | awk '{{awk_hex}} { n++; a = hex($1); if (a < hex("08180400") || a >= hex("081BFFE0")) { print "comp KEY outside the S4 group: " $0 > "/dev/stderr"; bad = 1 } } END { if (!n) print "comp KEY: nothing linked" > "/dev/stderr"; exit bad || !n }'
    # So is the delay's tempo sync, engine and UI (ADR 0302).
    grep -E ' [tT] .*(dsp::delay::sync::|ui::delay_sync::)' <<< "$syms" | awk '{{awk_hex}} { n++; a = hex($1); if (a < hex("08180400") || a >= hex("081BFFE0")) { print "delay sync outside the S4 group: " $0 > "/dev/stderr"; bad = 1 } } END { if (!n) print "delay sync: nothing linked" > "/dev/stderr"; exit bad || !n }'
    # And no solo code of theirs sits in bank 1: the quiet pulse's or its runs' (ADR 0283).
    # (awk alone: when all of it is inlined into `solo::play` there is none, and grep would fail.)
    awk '{{awk_hex}} / [tT] .*PulseQuiet/ { a = hex($1); if (a < hex("08100000") || a >= hex("08200000")) { print "VA solo code in bank 1: " $0 > "/dev/stderr"; bad = 1 } } END { exit bad }' <<< "$syms"
    # Nor any of batch E's SYMP pacing or DRUM fold out of line in bank 1:
    # they inline into admission's door entries (ADR 0320).
    awk '{{awk_hex}} / [tT] .*(DrumEngine>::runs$|DrumEngine>::follow_state$|SymPool>::pre_clear$|KsString>::clear_some$|Voice>::sym_pre_clear$|Voice>::drum_runs$|Voice>::sym_strike_adds$|Voice>::drum_follow_extra$)/ { a = hex($1); if (a < hex("08100000") || a >= hex("08200000")) { print "pacing or fold code in bank 1: " $0 > "/dev/stderr"; bad = 1 } } END { exit bad }' <<< "$syms"

# ITCM's state (ADR 0266, 0286): CPU-only, never a DMA's. Only the
# residents tools/itcm-residents.txt lists lie in `[__sitcm, __eitcm)`, and
# `AUDIO` is there wherever the synth is linked.
check-itcm elf:
    {{tools}} check-itcm {{elf}}

check-no-gate bin:
    #!/usr/bin/env bash
    set -euo pipefail
    n=$(LC_ALL=C grep -a -c -e BANK2-GATE-BUILD -e SLOT-GATE-BUILD -e 'PULL NOW' "{{bin}}") || [ $? -eq 1 ]
    if [ "${n:-0}" != 0 ]; then echo "{{bin}} is a bank2-gate build: never ship it" >&2; exit 1; fi

# Stock bootloader SD flash erases sectors 1..size/128K+1: a .bin of 917,504 B
# or more reaches sector 8, which wraps to sector 0 and erases the bootloader.
# Every shipped .bin stays strictly under it.
check-bin-size bin:
    #!/usr/bin/env bash
    set -euo pipefail
    n=$(($(wc -c < "{{bin}}")))
    if [ "$n" -ge 917504 ]; then echo "{{bin}} is $n B: the stock bootloader's SD flash would erase itself at 917,504 B or more" >&2; exit 1; fi
    echo "{{bin}}: $n B, $((917504 - n)) B under the SD-flash limit"

# Bank 1 is frozen (ADR 0198): the last-built firmware's bank 1 (the .bin
# without .bank2) may not outgrow its set's line in tools/bank1-budget.txt
# by more than 64 B, and must lower the line when it frees 1 KB. Sets
# without bank 2 (`--no-default-features`) carry no budget:
# code moved behind a door lands in their bank 1.
check-bank1 set:
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p target/bank1
    rust-objcopy -R .bank2 -O binary {{elf}} "target/bank1/{{set}}.bin"
    {{tools}} bank1-budget "{{set}}" "target/bank1/{{set}}.bin"

# Bank 2's room (ADR 0272): the last-built firmware's free space in S0-S3,
# S4-S5 and S6-S7, from its end symbols. Under 8 KB free in all fails (ADR
# 0251), and the bytes in use are held to the set's line in
# tools/bank2-budget.txt under bank 1's rules.
check-bank2 set:
    {{tools}} bank2-budget "{{set}}" {{elf}}

# Every budgeted set built as `check` builds it, one row each: bank 1's
# size, line and delta, and bank 2's where it has a line. A failed build
# is a row, not a stop. To move the lines, `BANK1_LOWER=1` or
# `BANK1_RAISE="ADR NNNN why"` (BANK2_* likewise) on `just check-firmware
# check-bench`; a raise appends `; ADR NNNN +delta why (from old)`.
bank-measure $CHIMERA_STAMP_CLEAN="1":
    #!/usr/bin/env bash
    set -uo pipefail
    mkdir -p target/bank1
    row() {
        local name=$1; shift
        {{fw_build}} -q "$@" >/dev/null 2>&1 || { echo "$name BUILD FAILED"; return; }
        rust-objcopy -R .bank2 -O binary {{elf}} "target/bank1/$name.bin" \
            && {{tools}} bank-row "$name" "target/bank1/$name.bin" {{elf}} \
            || echo "$name FAILED"
    }
    row default
    row orbit --features orbit
    row bank2-gate --features bank2-gate
    row orbit,usb-config-writer --features orbit,usb-config-writer
    for f in {{bench_sets}}; do row "$f" --no-default-features --features "$f"; done

# The .bk2's slot stubs and end markers (ADR 0272): chimera-utils checks
# their bytes, the size and the 0xFF reserves; here, every gap from a
# region's end symbol to its fixed point is 0xFF (lld's fill), each stub
# decodes to the trampoline, and no symbol but the stubs' own lies in a
# reserve or an end marker.
check-slots elf bk2:
    #!/usr/bin/env bash
    set -euo pipefail
    {{utils}} check-slots {{bk2}}
    syms=$(rust-nm -C {{elf}})
    sym() { awk -v s="$1" '{{awk_hex}} $3 == s { print hex($1) }' <<< "$syms"; }
    for gap in "__bank2_lo_end 0x08180000" "__bank2_s4_end 0x081BFFE0" "__bank2_s6_end 0x081FFFE0"; do
        read -r name to <<< "$gap"
        from=$(sym "$name"); to=$((to))
        [ -n "$from" ] || { echo "{{elf}}: $name missing: not the 1 MB bank2.x layout (ADR 0272)" >&2; exit 1; }
        n=$(($(head -c $((to - 0x08100000)) {{bk2}} | tail -c $((to - from)) | LC_ALL=C tr -d '\377' | wc -c)))
        if [ "$n" != 0 ]; then echo "{{bk2}}: $n B not 0xFF from $name to $(printf %#x $to): lld's fill did not hold" >&2; exit 1; fi
    done
    # The stubs are data to the ELF (objdump shows .word): their code bytes
    # from the .bk2, disassembled as Thumb.
    mkdir -p target/slots
    want='ldr r0, [pc, #0x14]; ldr r1, [pc, #0x18]; str r0, [r1]; dsb sy; isb sy; ldr r1, [r0]; ldr r2, [r0, #0x4]; msr msp, r1; bx r2; '
    for off in 0x80008 0xC0008; do
        dd if={{bk2}} of=target/slots/stub.raw bs=1 skip=$((off)) count=24 status=none
        rust-objcopy -I binary -O elf32-littlearm --rename-section .data=.text,code target/slots/stub.raw target/slots/stub.elf
        ops=$(rust-objdump -d --triple=thumbv7em-none-eabihf --no-show-raw-insn target/slots/stub.elf \
            | awk '/^ *[0-9a-f]+:/ { sub(/^ *[0-9a-f]+:[ \t]*/, ""); sub(/[ \t]*@.*/, ""); gsub(/\t/, " "); printf "%s; ", $0 }')
        if [ "$ops" != "$want" ]; then echo "{{bk2}}: the stub at +$off decodes to: $ops" >&2; exit 1; fi
    done
    awk '{{awk_hex}} { a = hex($1); o = (a - hex("08100000")) % hex("40000"); name = $3; for (i = 4; i <= NF; i++) name = name " " $i }
        a >= hex("08180000") && a < hex("08200000") && (o < hex("400") || o >= hex("3FFE0")) && name !~ /^(__slot_(mixer|edit)|__bank2_.*|\$.*|.*::SLOT_(MIXER|EDIT)(_END)?)$/ {
            print "in a slot reserve or end marker: " $0 > "/dev/stderr"; bad = 1 }
        END { exit bad }' <<< "$syms"
    echo "{{bk2}}: slots, fill and stubs ok"

# Draft a release of the path-clean firmware on the PUBLIC chimera-releases
# repo (private #413): `just release 0.1.0 [--dry-run]`. Refuses a dirty tree or a
# version already tagged or released; builds `release-bin`; names the files
# CHIMERA.BIN (8.3, so the stock bootloader lists it, private #558; the ORBIT build,
# the only firmware shipped), CHIMERA.BK2 (sealed for that .bin: dropped in
# the card root, the next boot installs it) and factory-v1.zip (the
# card's whole CHIMERA folder: every factory Sound, TAPE's sources, the
# demo projects and the factory controller maps) and NRPN.json (the NRPN
# chart for scripts, private #983) and chimera-usb.py (the update tool); writes
# SHA256SUMS and the notes from docs/alpha/RELEASE-NOTES.md.tmpl; asserts
# the assets are exactly those and none is a private file's bytes. A
# draft only: the maintainer publishes. --dry-run does everything but `gh release create`.
release version *flags:
    #!/usr/bin/env bash
    set -euo pipefail
    V={{version}}; REPO=joegiralt/chimera-releases; dry=0
    for f in {{flags}}; do
        case $f in --dry-run) dry=1;; *) echo "unknown flag $f" >&2; exit 1;; esac
    done
    [[ $V =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || { echo "version must look like 0.1.0" >&2; exit 1; }
    [ -z "$(git status --porcelain)" ] || { echo "dirty tree: commit or stash first" >&2; exit 1; }
    ! git rev-parse -q --verify "refs/tags/v$V" >/dev/null || { echo "v$V is already tagged" >&2; exit 1; }
    if gh release view "v$V" -R $REPO >/dev/null 2>&1; then echo "v$V is already released on $REPO" >&2; exit 1; fi
    just release-bin
    out="$PWD/target/release-assets/v$V"
    rm -rf "$out"; mkdir -p "$out"
    # One firmware ships: the ORBIT build, which does everything the plain build does (decided 2026-10-14),
    # with its bank 2 beside it, one build: the seal must match.
    cp target/release-bin/chimera-orbit.bin "$out/CHIMERA.BIN"
    cp target/release-bin/chimera-orbit.bk2 "$out/CHIMERA.BK2"
    {{utils}} bank2-seal --check "$out/CHIMERA.BIN" "$out/CHIMERA.BK2"
    for b in "$out/CHIMERA.BIN" "$out/CHIMERA.BK2"; do just check-bin-paths "$b"; done
    # No .bk2 under a .bin name: only the .bk2 starts CHIMERA2.
    if head -c 8 "$out/CHIMERA.BIN" | LC_ALL=C grep -qa CHIMERA2; then echo "CHIMERA.BIN is a .bk2" >&2; exit 1; fi
    head -c 8 "$out/CHIMERA.BK2" | LC_ALL=C grep -qa CHIMERA2 || { echo "CHIMERA.BK2 is not a .bk2" >&2; exit 1; }
    # The factory set: the card's CHIMERA folder as a tester copies it, one
    # root: the public build's Sounds and demo projects, TAPE's Sounds and
    # the sources they play in TAPES, the engine maps in MAPS (fresh from the param
    # tables), nothing private, refused unless every
    # count is the builds' (`chimera-tools factory-zip`). FACTORY_PUBLIC and
    # FACTORY_TAPES override the dirs and skip the fresh builds, --dry-run only.
    [ -z "${FACTORY_PUBLIC:-}${FACTORY_TAPES:-}" ] || [ $dry = 1 ] || { echo "FACTORY_PUBLIC and FACTORY_TAPES are for --dry-run only: a release packs fresh builds" >&2; exit 1; }
    if [ -z "${FACTORY_PUBLIC:-}" ]; then just factory-sounds; fi
    if [ -z "${FACTORY_TAPES:-}" ]; then just factory-tapes; fi
    pub=${FACTORY_PUBLIC:-target/factory-sounds/public}; tapes=${FACTORY_TAPES:-target/tapes-v1}
    rm -rf target/factory-maps; just engine-maps target/factory-maps
    counts=$({{tools}} factory-zip "$pub" "$tapes" target/factory-maps "$out/factory-v1.zip")
    echo "$counts"
    # The notes' counts: a number each, or the release stops.
    sounds=$(sed -n 's|^CHIMERA/SOUNDS: ||p' <<<"$counts")
    demos=$(sed -n 's|^CHIMERA/PROJECTS: ||p' <<<"$counts")
    [[ $sounds =~ ^[0-9]+$ && $demos =~ ^[0-9]+$ ]] || { echo "factory-zip's counts did not parse: $counts" >&2; exit 1; }
    # The NRPN chart for scripts (private #983), fresh from the chart the firmware
    # answers with; the guide's copy must be this one.
    {{utils}} nrpn-json > "$out/NRPN.json"
    cmp -s "$out/NRPN.json" docs/guide/NRPN.json || { echo "docs/guide/NRPN.json is stale: run just nrpn-guide" >&2; exit 1; }
    # It names the firmware it lists: this release, which is the workspace's version too.
    {{tools}} release-version "$V" "$out/NRPN.json"
    sed "s/^VERSION = \"dev\"/VERSION = \"$V\"/" tools/chimera-usb.py > "$out/chimera-usb.py"
    [ "$(python3 -I "$out/chimera-usb.py" --version)" = "$V" ] || { echo "chimera-usb.py is not stamped $V" >&2; exit 1; }
    (cd "$out" && sha256sum CHIMERA.BIN CHIMERA.BK2 NRPN.json chimera-usb.py factory-v1.zip > SHA256SUMS)
    # Nothing private ships: exactly these assets, and none is a private
    # file (the bootloader, a dev chimera.bin or .bk2).
    [ "$(ls "$out" | LC_ALL=C sort | tr '\n' ' ')" = "CHIMERA.BIN CHIMERA.BK2 NRPN.json SHA256SUMS chimera-usb.py factory-v1.zip " ] || { echo "unexpected assets in $out" >&2; exit 1; }
    for p in bootloader.bin chimera.bin chimera.bk2 target/chimera.bin target/chimera.bk2; do
        [ -f "$p" ] || continue
        h=$(sha256sum "$p" | cut -d' ' -f1)
        if grep -q "$h" "$out/SHA256SUMS"; then echo "asset is $p: refusing" >&2; exit 1; fi
    done
    # The demo list comes from projects.toml, so the notes never drift from the build.
    {{tools}} demos > "$out/demos.md"
    # The crates the firmware links (both variants), from Cargo, so the notices never drift either.
    for f in "" orbit; do cargo tree -q -p chimera-stm32 --target thumbv7em-none-eabihf -e normal --prefix none --format '{p} {l}' ${f:+--features=$f}; done \
        | grep -v -e '^chimera' -e 'proc-macro' | sed 's/ (\*)$//' | sort -u | sed 's/^\([^ ]*\) \(v[^ ]*\) \(.*\)$/- `\1` \2: \3/' \
        | sed 's|^\(- `u8g2-fonts` [^:]*\): *$|\1: MIT OR Apache-2.0; its fonts are U8g2'"'"'s, each under its own licence (https://github.com/olikraus/u8g2/blob/master/LICENSE)|' > "$out/crates.md"
    ! grep -q ': *$' "$out/crates.md" || { echo "a linked crate has no licence: add it to the notes" >&2; exit 1; }
    [ -s "$out/crates.md" ] || { echo "no crate list" >&2; exit 1; }
    sed -e "s/@VERSION@/$V/g" -e "s/@SOUNDS@/$sounds/g" -e "s/@PROJECTS@/$demos/g" -e "s/@COMMIT@/$(git rev-parse --short HEAD)/g" -e "s/@DATE@/$(date -u +%F)/g" \
        -e "/@DEMOS@/{r $out/demos.md" -e "d}" -e "/@CRATES@/{r $out/crates.md" -e "d}" docs/alpha/RELEASE-NOTES.md.tmpl > "$out/RELEASE-NOTES.md"
    rm "$out/demos.md" "$out/crates.md"
    ! grep -q '@[A-Z]*@' "$out/RELEASE-NOTES.md" || { echo "unfilled template field" >&2; exit 1; }
    assets=("$out/CHIMERA.BIN" "$out/CHIMERA.BK2" "$out/NRPN.json" "$out/chimera-usb.py" "$out/factory-v1.zip" "$out/SHA256SUMS")
    echo "assets:"; (cd "$out" && ls -l CHIMERA.BIN CHIMERA.BK2 NRPN.json chimera-usb.py factory-v1.zip SHA256SUMS && cat SHA256SUMS)
    if [ $dry = 1 ]; then
        echo "dry run: would draft v$V on $REPO with notes $out/RELEASE-NOTES.md"; exit 0
    fi
    gh release create "v$V" "${assets[@]}" -R $REPO --draft --title "Chimera $V" --notes-file "$out/RELEASE-NOTES.md"
    echo "drafted v$V on $REPO: review and publish it there"

# Fail if a binary carries a home directory, the cargo registry, the user name
# (private #413), a crate's source path or the remapped repo (`/build/chimera`).
check-bin-paths bin:
    #!/usr/bin/env bash
    set -euo pipefail
    if strings -a {{bin}} | grep -E -e '/home/' -e '\.cargo/registry' -e "$(id -un)" -e 'chimera-[a-z]*/src' -e '/build/chimera'; then
        echo "{{bin}} leaks a build path" >&2; exit 1
    fi

# Build all (desktop targets only)
build:
    cargo build -p chimera-core -p chimera-engine -p chimera-midi -p chimera-hal -p chimera-desktop

# Everything must pass before a commit (ADR 0013): core + hal tests (and core
# with the master tape back on, ADR 0055, and the whole suite without ORBIT), desktop
# tests and its no-MIDI build, the dosfstools cross-checks, the firmware built and linked with default
# features, with none, with ORBIT, each bench area (ALGO also with the master
# tape) and the filter probes, all with bank 2 (ADR 0194), clippy on host
# and firmware (every feature set), rustfmt and the stack check; each firmware set but no-default is held to its bank-1 budget (ADR 0198). The desktop needs ALSA's
# pkg-config file; point PKG_CONFIG_PATH at it if it is not installed
# system-wide. The host tool's tests run first, against a fake unit.
# chimera-circuits runs its fast tests here; its slow and ngspice
# references are #[ignore]d (chimera-circuits/README.md).
# Its firmware is stamped clean (CHIMERA_STAMP_CLEAN): a dirty tree's flag
# folds into code, and bank 1 is measured as the commit would build (private #874).
check $CHIMERA_STAMP_CLEAN="1":
    just check-tools
    just check-host
    just check-firmware
    just check-bench
    just clippy
    just loom
    cargo fmt --all -- --check
    just check-release

# `check`, a part at a time, as CI runs it in jobs of its own; each sets
# CHIMERA_STAMP_CLEAN itself. The tools' tests: chimera-tools', then the
# Python tools' (the secrets scan among them), against a fake unit. Each
# imports its tool by name, so they run through `discover`, which puts
# tools/ on the path (one: `python3 -m unittest discover -s tools -p
# test_chimera_usb.py`).
check-tools $CHIMERA_STAMP_CLEAN="1":
    cargo test -q -p chimera-tools
    python3 -m unittest discover -s tools -p 'test_*.py'
    just file-size

# The host tests: every crate's, each feature set's, the doors', the
# dosfstools cross-checks, the firmware's features', the desktop and the
# fuzz crates compiled.
check-host $CHIMERA_STAMP_CLEAN="1":
    cargo test {{host_crates}} --features chimera-hal/testkit
    cargo test -p chimera-core -p chimera-engine --features master-tape
    # The editor's glyph renderer against the console's `ed` and the sim's frame.
    cargo test -p chimera-screen
    # The editor's TAPE import: its steps make the CLI's files.
    cargo test -p chimera-tape-wasm
    cargo test -p chimera-core -p chimera-engine --no-default-features
    cargo test -p chimera-core --features fault-inject --test console_fault_test --test console_answer_test
    # The whole page walks, normal and LARGE (~15 s): ignored by `test` for their time (private #637).
    cargo test -p chimera-core --test all_pages_walk_test -- --ignored
    # WALK's kept glyph styles (ADR 0209): host only, never in firmware.
    cargo test -p chimera-core --features walk-styles --test tape_walk_glyph_test
    # bank 2's doors through the host's own (`--features bank2`).
    just test-bank2
    cargo test -p chimera-core --features bank2-gate --test console_parse_test --test console_answer_test --test bank2_status_test --test bank2_close_test --test self_update_test
    just test-fat-tools
    # TAPE's load tests under the firmware's own feature set.
    just test-firmware-features
    cargo test -p chimera-desktop
    cargo build -p chimera-desktop --no-default-features
    # The fuzz targets compile, so none rots unnoticed (private #505).
    for dir in */fuzz/; do cargo check --manifest-path "$dir/Cargo.toml" --bins || exit 1; done
    # Every host crate at once, features unified as a workspace build sees
    # them (bank 2's proxies in); the firmware crates build only for the target.
    cargo check --workspace --exclude chimera-stm32 --exclude chimera-board --exclude chimera-bootloader

# The host tests through bank 2's own host door (`--features bank2`), the
# lines a Mach-O host refused (chimera#4); `just test-bank2 --no-run` builds
# them only (CI's macOS job).
test-bank2 *flags:
    # TAPE's UI with bank 2 closed, through the host's own door (ADR 0175).
    cargo test -p chimera-core --features bank2 --test tape_closed_ui_test {{flags}}
    # The engine's own unit tests with bank 2 linked, each opening the host's door where it plays bank 2's code.
    cargo test -p chimera-engine --features bank2 --lib {{flags}}
    # TAPE's, the reverb's, VA's block, FM's and solos' (and the solos fuzzed against their pairs), the LFO raster's, FUZZ's, FB's, SEM's, GRAIN's, the VCA gate's, ALGO's and the streamed loads' bank-1 sides through the host's own door.
    cargo test -p chimera-engine --features bank2,test-support --test tape_proxy_test --test reverb_proxy_test --test va_proxy_test --test va_door_test --test va_solo_door_test --test va_solo_fuzz_test --test lfo_proxy_test --test fuzz_proxy_test --test fed_proxy_test --test sem_proxy_test --test stream_door_test --test glyph_door_test --test grain_proxy_test --test gate_proxy_test --test depth_proxy_test --test algo_door_test --test modal_door_test --test midi_door_test --test prism_door_test {{flags}}
    # ORBIT's runner and pages through the host's own door: open it plays as before the move, closed nothing (ADR 0208); a closed door keeps each Part's map record for its saves (private #815).
    cargo test -p chimera-core --features bank2 --test orbit_door_test --test part_eq_door_test --test part_peaks_door_test --test stereo_door_test --test comp_key_door_test --test randomize_door_test --test drum_variety_door_test --test nimble_door_test --test drum_groups_door_test --test part_voices_door_test --test feel_door_test --test algo_pages_door_test --test midi_ui_door_test --test midi_map_door_test --test midi_boot_door_test --test ed_door_test --test mpe_closed_door_test --test bindings_codec_test --test replace_guard_test --test controller_page_test --test library_ui_test --test exclusive_state_test {{flags}}
    # A DRUM Part's kit in the library and its status through the host's own door, open and closed (ADR 0305).
    cargo test -p chimera-core --features bank2 --test kit_library_test --test kit_library_closed_test {{flags}}
    # The project codec's round trips with the host's door open, as on a unit whose bank 2 judged good.
    cargo test -p chimera-core --features bank2 --test project_codec_test {{flags}}
    # Boot's last project and a load's record, door open as on the unit: a closed one drops the Sounds' maps.
    cargo test -p chimera-core --features bank2 --test project_boot_test {{flags}}

# The shipping firmware sets in release, each held to its bank budgets,
# ITCM and door placement; the jump stub and chimera-theory on the target.
check-firmware $CHIMERA_STAMP_CLEAN="1":
    # Every feature set in release: a build check, not a debug flash; their
    # dev builds sit at or past FLASH (private #303).
    {{fw_build}}
    just check-bank1 default
    just check-bank2 default
    just check-itcm {{elf}}
    {{fw_build}} --no-default-features
    {{fw_build}} --features orbit
    just check-bank1 orbit
    just check-bank2 orbit
    just check-itcm {{elf}}
    {{fw_build}} --features bank2-gate
    just check-bank1 bank2-gate
    just check-bank2 bank2-gate
    just check-itcm {{elf}}
    # ORBIT with usb-device writing the configuration, the static's fallback (ADR 0260).
    {{fw_build}} --features orbit,usb-config-writer
    just check-bank1 orbit,usb-config-writer
    just check-itcm {{elf}}
    # The gate's doors and placement, USB audio's stream among them (ADR
    # 0256); `release-bin` checks the default and ORBIT builds'.
    {{utils}} door-check {{elf}}
    just check-door-placed {{elf}}
    # The bootloader links cortex-m-rt's script itself: without it lld warns
    # and links an ELF with no vector table.
    out=$(cargo build -p chimera-bootloader --target thumbv7em-none-eabihf 2>&1) || { echo "$out"; exit 1; }; echo "$out"; if echo "$out" | grep -q "cannot find entry symbol"; then exit 1; fi
    rust-objdump -h {{target_dir}}/thumbv7em-none-eabihf/debug/chimera-bootloader | grep -q '[.]vector_table' || { echo "chimera-bootloader: no .vector_table" >&2; exit 1; }
    cargo build -p chimera-theory --target thumbv7em-none-eabihf

# Every bench area in release (the slowest builds).
check-bench $CHIMERA_STAMP_CLEAN="1":
    # The bench, an area a build: all of it no longer fits FLASH. Each is
    # door-checked, as bank2-split checks the builds it splits, and held to
    # its bank-1 budget (ADR 0198).
    for f in {{bench_sets}}; do {{fw_build}} --no-default-features --features "$f" || exit 1; {{utils}} door-check {{elf}} || exit 1; just check-bank1 "$f" || exit 1; just check-itcm {{elf}} || exit 1; done

# The release binaries, the single-cut sweep over the ORBIT .bk2 and the
# stack check over every set.
check-release $CHIMERA_STAMP_CLEAN="1":
    just release-bin
    # The single-cut sweep over the linked ORBIT .bk2 (ADR 0272), release.
    CHIMERA_BK2={{justfile_directory()}}/target/release-bin/chimera-orbit.bk2 cargo test --release -p chimera-image --test install_test -- --ignored single_cuts_through_the_linked_image
    just stack-check

# The tear pair matrix with words in every sector (ADR 0272): ~2.5 min in
# release, so not in `check`. Run it before any PR that touches
# chimera-image, the slot layout or bank2.x.
tear-matrix:
    cargo test --release -p chimera-image --test install_test -- --ignored two_tears_with_words_in_every_sector --nocapture

# The stack is the 63.75 KB of DTCM below the wave tables (ADR 0025): fail if any release function moves
# SP by 8 KB or more in one step, or by a register (a large value built on
# the stack instead of in a static); then `chimera-tools stack-depth` sums nested
# frames from `main` and from each interrupt entry (the audio's DMA1_STR0,
# render_half and the FX bus under it, MIDI's USART1 and USB's OTG_FS, one
# level charged its deeper, SysTick, HardFault), all nested at once, against
# the stack, each call through a pointer charged the deepest address-taken
# function (bank 2's door table among the data dumped, so a door entry is
# one; the USB poll's class calls the deepest class method), three deep;
# and that the audio
# interrupt reaches no small-profile code (ADR 0108). Checked for the default,
# no-default, orbit, bank2-gate and every bench set (`bench_sets`) feature
# sets; `just stack-check orbit`
# checks only `--features orbit` (CI's every push).
# Needs the llvm-tools rustup component; a missing llvm-objdump or an
# unreadable ELF fails the recipe instead of passing silently.
stack-check *features:
    #!/usr/bin/env bash
    set -euo pipefail
    bin="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin"
    objdump="$bin/llvm-objdump"
    nm="$bin/llvm-nm"
    test -x "$objdump" && test -x "$nm"
    elf={{elf}}
    sets=("" "--no-default-features" "--features orbit" "--features bank2-gate")
    for f in {{bench_sets}}; do sets+=("--no-default-features --features $f"); done
    if [ -n "{{features}}" ]; then sets=("--features {{features}}"); fi
    for features in "${sets[@]}"; do
        {{fw_build}} $features
        test -r "$elf"
        dis="$("$objdump" -d --mcpu=cortex-m7 --no-show-raw-insn -C "$elf")"
        data="$("$objdump" -s -j .rodata -j .data -j .bank2 "$elf")"
        if grep -E -e '^[0-9a-f]{8} <' -e 'sub(\.w)?[[:space:]]+sp, (sp, )?(#0x([2-9a-f][0-9a-f]{3}|[0-9a-f]{5,})$|r[0-9])' <<<"$dis" \
            | grep -B1 -E '^[[:space:]]' \
            | grep -v -e '^--$'; then
            echo "stack-check: large stack frame (features: ${features:-default})" >&2
            exit 1
        fi
        addr() { "$nm" "$elf" | awk -v s="$1" '{{awk_hex}} $3 == s { print hex($1) }'; }
        echo "stack-depth (features: ${features:-default})"
        stack=$(( $(addr _stack_start) - $(addr _stack_end) ))
        {{tools}} stack-depth "$stack" <<<"$dis"$'\n'"$data"
    done

# The source table's gate under loom (ADR 0087): every interleaving of
# one audio block loop and one UI close, wait, move and open; and a stream
# slot's want, cancel and fill against the card's claim; and the card
# bus's wakeups, no want stranded. Its own target dir: `--cfg loom` would
# rebuild everything else.
loom:
    RUSTFLAGS="--cfg loom" CARGO_TARGET_DIR=target/loom cargo test -p chimera-core --features test-support --test loom_source_table --test loom_stream_slot --test loom_card_bus --release

# The host tests of the unsafe code under Miri (ADR 0377, ADR 0378): the
# engine's in-place builds, the ALGO kernel's rows and the reverb's scratch
# and line indices (`unsafe_paths_test`), the stream rings and registry,
# the triple buffer across threads, the arena and the scope; strict
# provenance, and leaks allowed, as the host's arenas and projects are
# leaked for `'static` on purpose. On riscv64: libm's x86 sqrt and exp are
# inline asm, which Miri can't run, and the engine's ARM asm is
# register-only (read, not run). Sweeps with no unsafe in them are
# `#[cfg_attr(miri, ignore)]`. In parts (`just miri <part>`), each about
# 95 minutes at most on the workstation, so each nightly job fits its 240;
# `just miri` alone runs them all, about 7 hours. Needs the pinned nightly's `miri`
# and `rust-src` (`rustup component add miri rust-src`); where rust-src
# won't install, point MIRI_LIB_SRC at the `library/` of a rust-src from
# the same rustc commit (`rustc -vV`'s commit-hash).
miri part="all":
    #!/usr/bin/env bash
    set -euo pipefail
    export MIRIFLAGS="-Zmiri-strict-provenance -Zmiri-ignore-leaks" CARGO_TARGET_DIR=target/miri
    run() { cargo miri test --target riscv64gc-unknown-linux-gnu "$@"; }
    lib() { run -p chimera-engine --features test-support --lib -- "$@"; }
    # MODAL's two clear checks, about an hour together under Miri.
    clears=(dsp::modal::tests::dirty_clear_is_bit_identical_to_the_full_clear dsp::modal::tests::the_clear_scales_with_the_dirty_extent)
    part() {
        case $1 in
            modal-clears) lib --exact "${clears[@]}" ;;
            modal) lib dsp::modal --skip "${clears[0]}" --skip "${clears[1]}" ;;
            va) lib dsp::va ;;
            dsp) lib dsp:: --skip dsp::modal --skip dsp::va --skip dsp::drum ;;
            rest)
                lib dsp::drum
                lib --skip dsp::
                run -p chimera-engine --features test-support --test unsafe_paths_test
                run -p chimera-engine --features test-support,bank2 --test stream_registry_test --test stream_serve_test --test stream_slot_test --test stream_cursor_test --test stream_admit_test
                run -p chimera-core --features test-support --test triple_buffer_test --test arena_test --test scope_test
                ;;
            out-ring) run -p chimera-engine --features test-support,bank2 --test out_ring_test ;;
            *) echo "miri: no part '$1' (modal-clears, modal, va, dsp, rest, out-ring, all)" >&2; exit 1 ;;
        esac
    }
    if [ "{{part}}" = all ]; then
        for each in modal-clears modal va dsp rest out-ring; do part "$each"; done
    else
        part "{{part}}"
    fi

# Run tests
test:
    cargo test {{host_crates}} --features chimera-hal/testkit
    cargo test -p chimera-desktop --lib --tests
    cargo test -p chimera-core --features master-tape --test screen_golden_test
    just test-fat-tools
    just test-firmware-features

# TAPE's load tests under the shipping firmware's own core and engine
# features, read from Cargo's resolve of `--features orbit`: a gate the
# host's defaults hide but the firmware lacks fails here.
test-firmware-features:
    #!/usr/bin/env bash
    set -euo pipefail
    resolved() { cargo tree -q -p chimera-stm32 --target thumbv7em-none-eabihf --features orbit -e features -i "$1" --prefix none --format '{p} [{f}]' | sed -n "s/^$1 v.*\[\(.*\)\]$/\1/p" | head -1; }
    core=$(resolved chimera-core); engine=$(resolved chimera-engine)
    [[ ",$core," == *,tape,* ]] || { echo "the firmware's chimera-core has no tape: [$core]" >&2; exit 1; }
    f="$core,$(sed 's|\([^,]*\)|chimera-engine/\1|g' <<<"$engine")"
    echo "firmware features: $f"
    cargo test -p chimera-core --no-default-features --features "$f" --test tape_part_load_test --test tape_source_cell_test --test turn_reaches_engine_test

# The FAT layer checked by dosfstools (ADR 0048): mkfs.fat images must read
# back and fsck.fat -n must pass, after the suite and after console puts
# that a device error stopped, and a stock PreenFM3 tree kept bit-identical (private #405). The tests are #[ignore]d so a plain
# `cargo test` stays hermetic; without dosfstools this fails with an install
# message, it never skips.
test-fat-tools:
    cargo test -p chimera-fat --features chimera-hal/testkit --test dosfstools_test --test console_put_test --test stock_files_test -- --ignored

# Clippy on every target and feature set `check` builds, test targets included,
# and the single-letter names' ratchet
clippy: clippy-main clippy-bench idents

# Clippy on the host crates and the shipping firmware sets (CI runs it on
# every pull request), the jump stub among them. Each run also force-warns
# the lint ratchets' lints; `chimera-tools lint-ratchet` keeps their records and
# holds each file to its baseline (ADR 0348; `LINTS_LOWER=1` lowers them).
clippy-main:
    #!/usr/bin/env bash
    set -euo pipefail
    out=$(mktemp -d); trap 'rm -rf "$out"' EXIT
    run=0
    # Built first: `cargo run` in the pipe would wait on clippy's build lock.
    cargo build -q -p chimera-tools
    tool={{target_dir}}/debug/chimera-tools
    # host|firmware, then cargo clippy's arguments.
    lint() { side=$1; shift; run=$((run + 1)); cargo clippy --message-format=json-diagnostic-rendered-ansi "$@" -- -D warnings $("$tool" lint-ratchet --flags "$side") | "$tool" lint-ratchet --tee "$out/$side-$run.json"; }
    lint host {{host_crates}} -p chimera-desktop -p chimera-tools --features chimera-hal/testkit --all-targets
    lint host -p chimera-core -p chimera-engine --features master-tape --all-targets
    lint host -p chimera-screen --all-targets
    lint host -p chimera-tape-wasm --all-targets
    lint host -p chimera-core -p chimera-engine --no-default-features --all-targets
    lint host -p chimera-desktop --no-default-features --all-targets
    lint firmware -p chimera-stm32 -p chimera-board --target thumbv7em-none-eabihf
    lint firmware -p chimera-stm32 -p chimera-board --target thumbv7em-none-eabihf --no-default-features
    lint firmware -p chimera-stm32 -p chimera-board --target thumbv7em-none-eabihf --features orbit
    lint firmware -p chimera-stm32 -p chimera-board --target thumbv7em-none-eabihf --features bank2-gate
    lint host -p chimera-core --features bank2-gate --all-targets
    # bank2's tests, the door's proxies among them (private #811, private #1018).
    lint host -p chimera-core --features bank2,test-support --all-targets
    lint host -p chimera-engine --features bank2,test-support --all-targets
    lint host -p chimera-core --features walk-styles --test tape_walk_glyph_test
    lint firmware -p chimera-bootloader --target thumbv7em-none-eabihf
    # The self-update flasher's ITCM image (ADR 0344), and a gate build's.
    lint firmware -p chimera-flasher --features image --target thumbv7em-none-eabihf
    lint firmware -p chimera-flasher --features image,gate --target thumbv7em-none-eabihf
    "$tool" lint-ratchet "$out"/firmware-*.json --host "$out"/host-*.json

# Clippy on every bench area and usb-console alone
clippy-bench:
    for f in {{bench_sets}}; do cargo clippy -p chimera-stm32 -p chimera-board --target thumbv7em-none-eabihf --no-default-features --features "$f" -- -D warnings || exit 1; done
    # Every bench area at once: too big to link, but no area's code is dead.
    cargo clippy -p chimera-stm32 -p chimera-board --target thumbv7em-none-eabihf --no-default-features --features {{bench_all}} -- -D warnings
    cargo clippy -p chimera-stm32 -p chimera-board --target thumbv7em-none-eabihf --no-default-features --features {{bench_all}},master-tape -- -D warnings
    # usb-console alone: `stats` answers from no reader
    cargo clippy -p chimera-stm32 -p chimera-board --target thumbv7em-none-eabihf --no-default-features --features usb-console -- -D warnings

# No single-letter names (ADR 0342): clippy's `min_ident_chars` (`i` and `j`
# allowed in clippy.toml) over the host crates, bank 2's proxies, the ORBIT
# firmware, every bench area and the jump stub, in a target dir of its own so
# the lint's flag never re-checks `clippy`'s; `chimera-tools idents` drops one-line
# closures' parameters and holds each file to tools/idents-baseline.txt, a
# ratchet that only goes down (`IDENTS_LOWER=1 just idents` lowers it).
idents:
    #!/usr/bin/env bash
    set -euo pipefail
    export CARGO_TARGET_DIR={{target_dir}}/idents
    # Each run's records to a file of its own, parsed only once every run
    # has passed: IDENTS_LOWER never rewrites the baseline from part of them.
    mkdir -p "$CARGO_TARGET_DIR"; out=$(mktemp -d "$CARGO_TARGET_DIR/json.XXXXXX"); trap 'rm -rf "$out"' EXIT
    lint=(-q --message-format=json-diagnostic-short)
    flag=(-- -W clippy::min_ident_chars)
    # The lint's records only (the host crates' whole JSON is ~800 MB); a
    # failed cargo still fails the pipe.
    keep() { grep -F '"clippy::min_ident_chars"' || [ $? -eq 1 ]; }
    cargo clippy "${lint[@]}" -p chimera-core -p chimera-engine -p chimera-image -p chimera-midi -p chimera-hal -p chimera-desktop -p chimera-waves -p chimera-fat -p chimera-theory -p chimera-flasher -p chimera-utils -p chimera-circuits -p chimera-screen -p chimera-tools --features chimera-hal/testkit --all-targets "${flag[@]}" | keep > "$out/host.json"
    cargo clippy "${lint[@]}" -p chimera-core --features bank2,test-support --all-targets "${flag[@]}" | keep > "$out/core-bank2.json"
    cargo clippy "${lint[@]}" -p chimera-engine --features bank2,test-support --all-targets "${flag[@]}" | keep > "$out/engine-bank2.json"
    cargo clippy "${lint[@]}" -p chimera-stm32 -p chimera-board --target thumbv7em-none-eabihf --features orbit "${flag[@]}" | keep > "$out/orbit.json"
    cargo clippy "${lint[@]}" -p chimera-stm32 -p chimera-board --target thumbv7em-none-eabihf --no-default-features --features {{bench_all}},master-tape "${flag[@]}" | keep > "$out/bench.json"
    cargo clippy "${lint[@]}" -p chimera-bootloader --target thumbv7em-none-eabihf "${flag[@]}" | keep > "$out/bootloader.json"
    cargo clippy "${lint[@]}" -p chimera-flasher --features image,gate --target thumbv7em-none-eabihf "${flag[@]}" | keep > "$out/flasher.json"
    CARGO_TARGET_DIR={{target_dir}} {{tools}} idents "$out"/*.json

# File size limits (ADR 0342): .rs files over 1,000 lines warned, over 2,000
# failed.
file-size:
    {{tools}} file-size

# Render every screen (the golden cases and the atlas) with the real renderer
# and write docs/screens/<case>.png at 2x (nearest neighbour), replacing the
# old set. Needs ImageMagick (`magick`).
# SCREEN_DUMP must be absolute: cargo runs the test binary with its CWD set
# to chimera-core/, not the workspace root, so a relative path lands there.
screens:
    rm -rf target/screens docs/screens/*.png && mkdir -p target/screens docs/screens
    SCREEN_DUMP="$(pwd)/target/screens" cargo test -p chimera-core --test screen_golden_test --test screen_atlas_test -q
    for f in target/screens/*.ppm; do magick "$f" -filter point -resize 200% "docs/screens/$(basename "$f" .ppm).png"; done

# The USB console's developer commands (CHIMERA_USB=sim for the desktop sim)
usb +cmd:
    {{tools}} usb {{cmd}}
shot *args:
    python3 tools/chimera-usb.py shot {{args}}
stats:
    {{tools}} usb stats
status:
    python3 tools/chimera-usb.py status
# About 10 s, up to 45 the first time while it writes two 4 MiB files in
# /CHIMERA/BENCH; it plays a chord on channel 1. `just card seed=N` repeats
# a run's random reads; `just card clean` removes /CHIMERA/BENCH.
# Bench beds: `beds write DIR` (chirp WAVs), `beds check OUT.CHK bed0.SRC …` (the CRC table `put-beds` sends)
beds *args:
    {{utils}} beds {{args}}
# Drop-outs in a MOTU recording of stream 0: `just dropouts find rec.wav --ref bed0.wav [--channel N]`
dropouts *args:
    {{utils}} dropouts {{args}}
# The card's read speed beside audio and the streams it holds (a bench build first: `bench-stress` or `bench-tape`)
card *args:
    {{tools}} usb card {{args}}
# A project file onto the card over USB (ADR 0092), saved as the unit saves:
# `just put avril14.prj /CHIMERA/PROJECTS/P0000014.A`. 1 MiB at most; never the open project.
put local remote:
    {{tools}} usb put "{{local}}" "{{remote}}"
# A TAPE source onto the card (ADR 0106), in checked chunks, sealed:
# `just put-tape chimera-card/CHIMERA/TAPES/0BADF00D.SRC`. A re-run answers OK PRESENT.
put-tape file:
    {{tools}} usb put "{{ if file =~ '^/' { file } else { invocation_directory() / file } }}" /CHIMERA/TAPES/
# The bench's check table onto the card (the product build runs; 9 KiB at most): `just put-beds BEDS.CHK`
put-beds file:
    {{tools}} usb put "{{ if file =~ '^/' { file } else { invocation_directory() / file } }}" /CHIMERA/BENCH/BEDS.CHK
# The project files on the card and their sizes; `just ls tapes`: the sources
ls *args:
    {{tools}} usb ls {{args}}
# The lost-cluster sweep at the next boot (ADR 0094): the unit restarts into it; `just status` reads it
sweep:
    {{tools}} usb sweep

# Flash firmware to PreenFM3, both halves in one go (`chimera-usb.py update
# <bin> <bk2>`; a tester copies the .bk2 to the card root instead): the .bk2 staged on the card under the
# running firmware (or after the flash, for one from before bank 2), the
# .bin by DFU (`to-dfu` sends `dfu` with the console up; without it, bridge
# BOOT0 and re-plug; dfu-util's 74 after `:leave` counts only if the
# download completed), the first boot installing the .bk2, then `status`
# showing it open.
flash:
    #!/usr/bin/env bash
    set -euo pipefail
    just _fw target/chimera
    python3 tools/chimera-usb.py update target/chimera.bin target/chimera.bk2

# Flash one bench area to PreenFM3 via DFU: `just flash-bench <area> [extra]`,
# area one of algo, routing, memory, stress, orbit, tape, prism; extra more
# features (`just flash-bench stress orbit`: STRESS plays ORBIT;
# `just flash-bench algo master-tape`: the REEL row). A bench's .bk2 is
# split, not installed: under a console build first, `chimera-tools
# usb bank2 target/chimera-bench.bk2` stages it (exit 2,
# needs firmware) and the bench's first boot installs it; without that, the
# bench can't run (it lives in bank 2, ADR 0194). All of the bench no
# longer fits FLASH at once; a bench build has no console `put` (re-flash
# the shipping build to move files). The bench holds its screens for minutes
# before the UI loop (and so the console) starts, so a 74 after a
# completed download is accepted unwaited.
flash-bench area extra="":
    #!/usr/bin/env bash
    set -euo pipefail
    features="bench-{{area}}"
    if [ -n "{{extra}}" ]; then features="$features,{{extra}}"; fi
    just _fw target/chimera-bench --no-default-features --features "$features"
    echo "bank 2 not installed by this: stage target/chimera-bench.bk2 first (chimera-tools usb bank2, under a console build)"
    {{tools}} usb to-dfu
    log=$(mktemp) && trap 'rm -f "$log"' EXIT
    rc=0 && dfu-util -a0 -d 0x0483:0xdf11 -D target/chimera-bench.bin -s 0x8020000:leave 2>&1 | tee "$log" || rc=$?
    if [ "$rc" -eq 74 ] && grep -q 'File downloaded successfully' "$log"; then
        echo "bench running ~4 min; console appears after"
    elif [ "$rc" -ne 0 ]; then exit "$rc"; fi

# The performance acceptance scene (chimera-releases#41 item 10) on the
# firmware the unit runs: six Parts, ORBIT, MPE, built-in CC bursts, the FX
# woken near the voice limit, the Part EQ and the compressor's key; its
# worst block against the deadline, overruns and sheds. The gate for a bill
# or share change. `just accept-scene --seconds 90 --wav take.wav`.
accept-scene *args:
    {{tools}} accept-scene {{args}}

# Flash the fault-injection build (console `fault dma <1|2>`, for private #25;
# `fault card`) with its bank 2, both halves as `flash` does: `fault-inject`
# less `put`, so TAPE streams and `fault card` has reads to fail. A test
# build only.
flash-fault:
    #!/usr/bin/env bash
    set -euo pipefail
    just _fw target/chimera-fault --no-default-features --features fault-inject
    python3 tools/chimera-usb.py update target/chimera-fault.bin target/chimera-fault.bk2

# Copyright and licence headers (ADR 0330) on every published .rs, .py,
# .sh, linker script and this Justfile, upstream authors' lines above ours:
# inserts missing ones, rewrites stale ones; the name line and the licence
# ID are constants in chimera-tools/src/headers.rs, whose tests fail `check`
# on a file without one.
headers:
    {{tools}} headers

# Copy the stock bootloader (0x08000000, 128 KB) to ~/chimera-backups with a
# .sha256, never over an existing file. Upload only: it never writes the
# unit. Needs DFU (the console's `dfu` or the BOOT0 jumper). Never commit the
# copy; docs/recovery.md has the restore.
backup-bootloader:
    #!/usr/bin/env bash
    set -euo pipefail
    out=~/chimera-backups/preenfm3-bootloader-$(date +%F).bin
    if [ -e "$out" ]; then echo "backup-bootloader: $out exists, not overwriting" >&2; exit 1; fi
    mkdir -p ~/chimera-backups
    trap 'rm -f "$out"; exit 1' ERR INT TERM  # a failed or interrupted read leaves no partial backup
    {{tools}} usb to-dfu
    dfu-util -a0 -d 0483:df11 -s 0x08000000:131072 -U "$out"
    test "$(($(wc -c < "$out")))" -eq 131072
    trap - ERR INT TERM
    cd ~/chimera-backups && sha256sum "$(basename "$out")" > "$(basename "$out").sha256"
    echo "$out"

# Coverage-guided fuzz, every target of every fuzz crate (`cargo fuzz list`)
# for `secs` each: the Sound and project decoders and the library peek,
# seeded with the v1 fixtures and NEW, so ORBIT's records are in the corpus
# from the start (and both map records, 0x001E and 0x001F, in the Sound
# seeds); the TAPE importer's WAV reader, seeded with small WAVs; the TX81Z
# bank parser and map, and the MIDI byte parser with its controller layer,
# from an empty corpus (never a real bank). Needs cargo-fuzz; the toolchain is
# rust-toolchain.toml's (a nightly).
fuzz secs="300":
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p chimera-core/fuzz/corpus/decode_sound chimera-core/fuzz/corpus/decode_project chimera-desktop/fuzz/corpus/read_wav
    cp chimera-core/tests/fixtures/v1/*.snd chimera-core/fuzz/seeds/decode_sound/*.snd chimera-core/fuzz/corpus/decode_sound/
    cp chimera-core/tests/fixtures/v1/project.prj chimera-core/fuzz/corpus/decode_project/
    cp chimera-core/tests/fixtures/v1/orbit.prj chimera-core/fuzz/seeds/decode_project/*.prj chimera-core/fuzz/corpus/decode_project/
    cp chimera-desktop/fuzz/seeds/read_wav/*.wav chimera-desktop/fuzz/corpus/read_wav/
    # A prebuilt cargo-fuzz defaults to its own triple (musl: no sanitizer).
    host="$(rustc -vV | sed -n 's/^host: //p')"
    for dir in */fuzz/; do
        for target in $(cd "$dir" && cargo fuzz list); do
            (cd "$dir" && cargo fuzz run --target "$host" "$target" -- -max_total_time={{secs}})
        done
    done

# chimera-utils (ADR 0098): Chimera's DSP against external references, on
# the host, built in the `utils` profile. Paths from the environment
# (chimera-utils/README.md); outputs in target/mv. Flags such as --jobs N go
# after the arguments.

# REF (a program on the contract, or midiverb) vs a Chimera DEVICE
ab ref device *knobs:
    {{utils}} ab {{ref}} {{device}} {{knobs}}

# MidiVerb II references (default programs 1-49)
mv-refs *progs:
    {{utils}} mv-refs {{progs}}

# Fit a reverb TYPE's knobs to MidiVerb II programs
mv-fit type +progs:
    {{utils}} mv-fit {{type}} {{progs}}

# Re-measure a TYPE's fits: residuals and PASS/FAIL per preset
mv-verify type *flags:
    {{utils}} mv-verify {{type}} {{flags}}

# RMS-matched A/B WAVs of a TYPE's fits on the listening set
mv-ab type:
    {{utils}} mv-ab {{type}}

# A MidiVerb II program's structure from the decompiled listing
mv-structure +progs:
    {{utils}} mv-structure {{progs}}

# The chorus slot's TYPEs on a stab and a sine, stereo WAVs into dir, and each TYPE's host cost (private #794)
chorus-listen dir:
    {{utils}} chorus-listen {{dir}}

# DRUM's host prototypes (0.4, private #214): each machine's hits and pattern, a kit, COMBINE, low-bit clips
drum-render dir="../drum-renders":
    {{utils}} drum-render {{dir}}

# HARMONIC engine host prototype (0.4): auditions of partial count, map, DENSITY, modules, morph
harmonic-render dir="../harmonic-renders":
    {{utils}} harmonic-render {{dir}}

# VA's macro oscillator KINDs, host prototypes: HARMONIC, SWARM, PARTICLE phrases and sweeps
macro-render dir="../macro-osc-renders":
    {{utils}} macro-render {{dir}}

# TAPE's Hermite read against a polyphase sinc, 24 kHz source, -12..+24 st (private #698)
tape-interp-ab dir:
    {{utils}} tape-interp-ab {{dir}}

# Loudness, vibrato, drift, breath share, formants and vowel motion of WAVs
voice-stats +wavs:
    {{utils}} voice-stats {{wavs}}

# Waveforms, spectra and envelope-peak tracks of WAVs side by side, as an SVG
voice-plot out +wavs:
    {{utils}} voice-plot {{out}} {{wavs}}

# The reverb fixes' clips and numbers: ROOM snare, QUAD stab at three sends, ROOM DECAY sweep
reverb-clips dir label:
    {{utils}} reverb-clips {{dir}} {{label}}
