// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A SETTINGS list or leaf: its row labels and crumbs from the top.
pub struct Node<T> {
    pub labels: Vec<&'static str>,
    pub crumbs: Vec<&'static str>,
    pub of: T,
}

/// A leaf, and its page.
pub type Leaf = Node<&'static chimera_core::ui::settings::leaves::OnePage>;

impl<T> Node<T> {
    /// `settings_<crumbs>`, lowercased; the top list is `settings_top`.
    pub fn name(&self) -> String {
        if self.crumbs.is_empty() {
            return "settings_top".into();
        }
        let mut n = String::from("settings");
        for c in &self.crumbs {
            n.push('_');
            n.push_str(&c.to_lowercase().replace(' ', "_"));
        }
        n
    }
}

/// Every list and leaf of the SETTINGS tree, depth first from `ROOT`.
pub fn tree() -> Vec<Node<chimera_core::ui::settings::Kind>> {
    use chimera_core::ui::settings::{Kind, ROOT, rows};
    fn walk(
        path: &mut Vec<u8>,
        labels: &mut Vec<&'static str>,
        crumbs: &mut Vec<&'static str>,
        out: &mut Vec<Node<Kind>>,
    ) {
        for (i, r) in rows(path).iter().enumerate() {
            path.push(i as u8);
            labels.push(r.label);
            crumbs.push(r.crumb);
            if matches!(r.kind, Kind::Leaf(_) | Kind::List(_)) {
                out.push(Node {
                    labels: labels.clone(),
                    crumbs: crumbs.clone(),
                    of: r.kind,
                });
            }
            walk(path, labels, crumbs, out);
            path.pop();
            labels.pop();
            crumbs.pop();
        }
    }
    let mut out = vec![Node {
        labels: vec![],
        crumbs: vec![],
        of: ROOT.kind,
    }];
    walk(&mut Vec::new(), &mut Vec::new(), &mut Vec::new(), &mut out);
    out
}

/// Every leaf of the SETTINGS tree, depth first.
pub fn leaves() -> Vec<Leaf> {
    use chimera_core::ui::settings::Kind;
    tree()
        .into_iter()
        .filter_map(|n| match n.of {
            Kind::Leaf(chain) => Some(Node {
                labels: n.labels,
                crumbs: n.crumbs,
                of: chain,
            }),
            _ => None,
        })
        .collect()
}

/// The def id of the page shown.
pub fn page_def_id(ui: &UiState) -> u16 {
    use chimera_core::ui::page::{PageId, PageKey};
    match ui.page() {
        PageKey::Part { def, .. } => def,
        PageKey::Legacy(PageId::System(id) | PageId::Demo(id)) => id,
    }
}

/// Out of SETTINGS, MENU, then down the tree by row label: PLUS to each
/// row, EDIT.
pub fn to_leaf(ui: &mut UiState, labels: &[&str]) {
    use chimera_core::ui::settings::rows;
    for _ in 0..8 {
        if !ui.in_settings() {
            break;
        }
        tap(ui, ButtonId::Menu);
    }
    tap(ui, ButtonId::Menu);
    let mut path = Vec::new();
    for l in labels {
        let i = rows(&path)
            .iter()
            .position(|r| r.label == *l)
            .unwrap_or_else(|| panic!("no row {l} under {path:?}"));
        plus(ui, i);
        feed(ui, Input::press(ButtonId::Edit));
        path.push(i as u8);
    }
    assert_eq!(
        ui.location(),
        chimera_core::ui::nav::Location::settings_at(&path, 0),
        "{labels:?}"
    );
}
