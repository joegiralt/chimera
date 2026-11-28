// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::dsp::tape_engine::TapeModel;
use std::fmt::Write as _;

use super::{Src, file_name, legend};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const PAGE: &str = include_str!("page.html");

/// The row's author, linked when its URL is http(s); an empty author shows
/// the URL.
fn credit(s: &Src) -> String {
    let url = s.url.as_deref().filter(|u| !u.is_empty());
    let name = match (s.author.as_str(), url) {
        ("", Some(u)) => u,
        (a, _) => a,
    };
    match url {
        Some(u) if u.starts_with("https://") || u.starts_with("http://") => format!(
            "<a href=\"{}\" rel=\"noopener noreferrer\">{}</a>",
            esc(u),
            esc(name)
        ),
        _ => esc(name),
    }
}

/// The listening page: a section per model, in `TapeModel::ALL`'s order,
/// a row per source, each with its transport.
pub fn page(rows: &[(TapeModel, &Src)]) -> String {
    let mut out = String::new();
    for m in TapeModel::ALL {
        let mut it = rows.iter().filter(|r| r.0 == m).peekable();
        if it.peek().is_none() {
            continue;
        }
        let name = crate::factory_tapes::model_word(m);
        let _ = write!(
            out,
            "<section><h2>{name}</h2><p class=\"legend\">{}</p>",
            esc(legend(m))
        );
        for &(m, s) in it {
            let credit = credit(s);
            let _ = write!(
                out,
                r#"<article class="track" data-dry="{dry}" data-wet="{wet}">
<div class="meta"><h3>{title}</h3><p>{credit} · {licence}</p></div>
<div class="transport">
<button type="button" data-act="play" aria-label="Play">▶</button>
<button type="button" data-act="stop" aria-label="Stop">■</button>
<button type="button" data-act="back" aria-label="Back 2 s">−2s</button>
<button type="button" data-act="fwd" aria-label="Forward 2 s">+2s</button>
<input type="range" data-act="seek" min="0" max="1000" value="0" aria-label="Seek">
<span class="time">0:00 / 0:00</span>
<button type="button" class="loop" data-act="loop" aria-pressed="false">LOOP</button>
<button type="button" class="ab" data-act="ab" aria-pressed="true" title="A/B: the dry source or the render, at the same place">WET</button>
</div>
</article>
"#,
                dry = esc(&file_name(m, s, "dry")),
                wet = esc(&file_name(m, s, "wet")),
                title = esc(&s.title),
                licence = esc(&s.licence),
            );
        }
        out.push_str("</section>\n");
    }
    PAGE.replace("<!--SECTIONS-->", &out)
}

/// One render on a `rows_page` row: its label, its WAV (relative to the
/// page) and a measurement line.
#[derive(Clone, Debug)]
pub struct Player {
    pub label: String,
    pub file: String,
    pub info: String,
    /// The info line stands out (a measurement for the ear).
    pub flag: bool,
}

/// A `rows_page` section, in page order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Sounds,
    /// The effects demo projects (spec § 5).
    Demos,
    /// The private ports.
    Private,
}

impl Section {
    pub const ALL: [Section; 3] = [Section::Sounds, Section::Demos, Section::Private];

    fn heading(self) -> &'static str {
        match self {
            Section::Sounds => "SOUNDS",
            Section::Demos => "DEMO PROJECTS",
            Section::Private => "PRIVATE",
        }
    }
}

/// A row of a `rows_page`: a title and its badge, text lines (flagged
/// lines stand out), labelled facts, a player per render, and the section
/// it goes in.
#[derive(Clone, Debug)]
pub struct Row {
    pub title: String,
    pub badge: Option<&'static str>,
    pub lines: Vec<(String, bool)>,
    pub facts: Vec<(&'static str, Vec<String>)>,
    pub players: Vec<Player>,
    pub section: Section,
}

const ROWS_PAGE: &str = include_str!("rows.html");

/// A static listening page over any rows (the factory Sounds'), each
/// render a plain `<audio>` player: the folder publishes as it is. Each
/// section shows only when it has rows.
pub fn rows_page(title: &str, intro: &str, rows: &[Row]) -> String {
    let mut out = String::new();
    for section in Section::ALL {
        let mut it = rows.iter().filter(|r| r.section == section).peekable();
        if it.peek().is_none() {
            continue;
        }
        let class = if section == Section::Private {
            " class=\"private\""
        } else {
            ""
        };
        let _ = writeln!(out, "<section{class}><h2>{}</h2>", section.heading());
        for r in it {
            let badge = r.badge.map_or(String::new(), |b| {
                format!(
                    " <span class=\"badge {}\">{}</span>",
                    esc(&b.to_lowercase()),
                    esc(b)
                )
            });
            let _ = write!(
                out,
                "<article class=\"track\"><div class=\"meta\"><h3>{}{badge}</h3></div><div class=\"lines\">",
                esc(&r.title)
            );
            for (l, flag) in &r.lines {
                let c = if *flag { " class=\"flag\"" } else { "" };
                let _ = write!(out, "<p{c}>{}</p>", esc(l));
            }
            out.push_str("</div>\n");
            if !r.facts.is_empty() {
                out.push_str("<dl class=\"facts\">");
                for (label, lines) in &r.facts {
                    let _ = write!(out, "<dt>{}</dt>", esc(label));
                    for l in lines {
                        let _ = write!(out, "<dd>{}</dd>", esc(l));
                    }
                }
                out.push_str("</dl>\n");
            }
            for p in &r.players {
                let _ = writeln!(
                    out,
                    "<div class=\"player\"><div class=\"label\"><b>{}</b><span{}>{}</span></div>\
                     <audio controls preload=\"none\" src=\"{}\"></audio></div>",
                    esc(&p.label),
                    if p.flag { " class=\"flag\"" } else { "" },
                    esc(&p.info),
                    esc(&p.file)
                );
            }
            out.push_str("</article>\n");
        }
        out.push_str("</section>\n");
    }
    ROWS_PAGE
        .replace("<!--TITLE-->", &esc(title))
        .replace("<!--INTRO-->", &esc(intro))
        .replace("<!--SECTIONS-->", &out)
}
