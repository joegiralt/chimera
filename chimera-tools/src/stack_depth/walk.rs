// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The deepest chain from a root: frames summed down direct calls, a tail
//! call counted alone, a pointer call charged, recursion cut.

use super::parse::Func;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A function's place in the graph: ids follow name order, so comparing
/// ids compares names.
type Id = usize;

/// The call graph, every name (functions and the callees they name) by id.
pub struct Graph<'funcs> {
    names: Vec<&'funcs str>,
    ids: BTreeMap<&'funcs str, Id>,
    funcs: Vec<Option<&'funcs Func>>,
    calls: Vec<Vec<Id>>,
    tails: Vec<Vec<Id>>,
    /// Each function's strongly connected component, its ids sorted.
    comp: Vec<Vec<Id>>,
}

impl<'funcs> Graph<'funcs> {
    pub fn new(funcs: &'funcs BTreeMap<String, Func>) -> Self {
        let mut every: BTreeSet<&str> = funcs.keys().map(String::as_str).collect();
        for func in funcs.values() {
            every.extend(func.calls.iter().chain(&func.tails).map(String::as_str));
        }
        let names: Vec<&str> = every.into_iter().collect();
        let ids: BTreeMap<&str, Id> = names
            .iter()
            .enumerate()
            .map(|(id, name)| (*name, id))
            .collect();
        let lookup = |set: &'funcs BTreeSet<String>| {
            set.iter()
                .filter_map(|name| ids.get(name.as_str()).copied())
                .collect::<Vec<Id>>()
        };
        let funcs_by_id: Vec<Option<&Func>> = names.iter().map(|name| funcs.get(*name)).collect();
        let calls = funcs_by_id
            .iter()
            .map(|func| func.map(|func| lookup(&func.calls)).unwrap_or_default())
            .collect();
        let tails = funcs_by_id
            .iter()
            .map(|func| func.map(|func| lookup(&func.tails)).unwrap_or_default())
            .collect();
        let mut graph = Self {
            names,
            ids,
            funcs: funcs_by_id,
            calls,
            tails,
            comp: Vec::new(),
        };
        graph.comp = graph.components();
        graph
    }

    pub fn id(&self, name: &str) -> Option<Id> {
        self.ids.get(name).copied()
    }

    /// Each function's strongly connected component (Tarjan, iterative):
    /// the functions it can recurse through, itself alone if none.
    fn components(&self) -> Vec<Vec<Id>> {
        let count = self.names.len();
        let edges: Vec<Vec<Id>> = (0..count)
            .map(|id| {
                self.calls[id]
                    .iter()
                    .chain(&self.tails[id])
                    .copied()
                    .collect::<BTreeSet<Id>>()
                    .into_iter()
                    .collect()
            })
            .collect();
        let (mut index, mut low) = (vec![usize::MAX; count], vec![0; count]);
        let (mut stack, mut on, mut comp) =
            (Vec::new(), vec![false; count], vec![Vec::new(); count]);
        let mut next = 0;
        for root in 0..count {
            if index[root] != usize::MAX {
                continue;
            }
            let mut work = vec![(root, 0)];
            while let Some((node, edge)) = work.pop() {
                if edge == 0 {
                    index[node] = next;
                    low[node] = next;
                    next += 1;
                    stack.push(node);
                    on[node] = true;
                }
                if let Some(&callee) = edges[node].get(edge) {
                    work.push((node, edge + 1));
                    if index[callee] == usize::MAX {
                        work.push((callee, 0));
                    } else if on[callee] {
                        low[node] = low[node].min(index[callee]);
                    }
                    continue;
                }
                if let Some(&(parent, _)) = work.last() {
                    low[parent] = low[parent].min(low[node]);
                }
                if low[node] == index[node] {
                    let mut members = Vec::new();
                    while let Some(member) = stack.pop() {
                        on[member] = false;
                        members.push(member);
                        if member == node {
                            break;
                        }
                    }
                    members.sort_unstable();
                    for member in &members {
                        comp[*member].clone_from(&members);
                    }
                }
            }
        }
        comp
    }
}

/// A chain's deepest path: its bytes and the steps down it.
#[derive(Clone, Debug, Default)]
pub struct Reach {
    pub bytes: u64,
    pub chain: Vec<String>,
}

/// What a walk from one root found.
#[derive(Debug, Default)]
pub struct Walk {
    pub bytes: u64,
    pub chain: Vec<String>,
    /// The functions a call back into the chain was cut at.
    pub cut: BTreeSet<String>,
    /// The functions whose pointer calls were charged.
    pub indirect: BTreeSet<String>,
}

/// How a walk charges pointer calls.
pub struct Charges<'rules> {
    /// What one pointer call costs.
    pub charge: u64,
    /// A function whose pointer calls are door entries: its named targets'
    /// depth instead, where they are found.
    pub doors: &'rules BTreeMap<String, Vec<String>>,
    /// A door entry its named callers alone reach: each caller's pointer
    /// calls cost the deeper of it and `charge`.
    pub only: &'rules [(&'static str, &'static [&'static str])],
}

struct Walker<'graph, 'funcs, 'rules> {
    graph: &'graph Graph<'funcs>,
    charges: &'rules Charges<'rules>,
    also: BTreeMap<Id, Vec<Id>>,
    memo: HashMap<(Id, Vec<Id>), Reach>,
    on: Vec<bool>,
    cut: BTreeSet<Id>,
    indirect: BTreeSet<Id>,
}

impl Walker<'_, '_, '_> {
    fn go(&mut self, node: Id) -> Reach {
        let graph = self.graph;
        let name = graph.names[node];
        if self.on[node] {
            self.cut.insert(node);
            return Reach {
                bytes: 0,
                chain: vec![format!("{name} (recursion)")],
            };
        }
        let key = (
            node,
            graph.comp[node]
                .iter()
                .copied()
                .filter(|member| self.on[*member])
                .collect::<Vec<_>>(),
        );
        if let Some(found) = self.memo.get(&key) {
            return found.clone();
        }
        let (frame, pointer) =
            graph.funcs[node].map_or((0, false), |func| (func.frame, func.pointer_calls > 0));
        let mut best = Reach::default();
        let known: Vec<Id> = self
            .charges
            .doors
            .get(name)
            .into_iter()
            .flatten()
            .filter_map(|target| graph.funcs_id(target))
            .collect();
        if pointer && known.is_empty() {
            self.indirect.insert(node);
            best = Reach {
                bytes: self.charges.charge,
                chain: vec![format!("(a pointer call, {} B)", self.charges.charge)],
            };
        }
        self.on[node] = true;
        let mut targets: Vec<Id> = if !pointer {
            Vec::new()
        } else if known.is_empty() {
            self.also.get(&node).cloned().unwrap_or_default()
        } else {
            known
        };
        targets.sort_unstable();
        for target in targets {
            let reach = self.go(target);
            if reach.bytes > best.bytes {
                let mut chain = vec![format!(
                    "(the door's) {}",
                    reach.chain.first().map_or("", String::as_str)
                )];
                chain.extend(reach.chain.into_iter().skip(1));
                best = Reach {
                    bytes: reach.bytes,
                    chain,
                };
            }
        }
        for call in graph.calls[node].clone() {
            let reach = self.go(call);
            if reach.bytes > best.bytes {
                best = reach;
            }
        }
        let mut own = Reach {
            bytes: frame + best.bytes,
            chain: std::iter::once(name.to_owned()).chain(best.chain).collect(),
        };
        for tail in graph.tails[node].clone() {
            let reach = self.go(tail);
            if reach.bytes > own.bytes {
                own = reach;
            }
        }
        self.on[node] = false;
        self.memo.insert(key, own.clone());
        own
    }
}

impl Graph<'_> {
    /// The id of a function the image holds (not a callee it only names).
    fn funcs_id(&self, name: &str) -> Option<Id> {
        self.id(name).filter(|id| self.funcs[*id].is_some())
    }

    /// The deepest chain from `root`. A call back into the chain costs 0,
    /// so a recursion's worst case is its longest simple path, every
    /// function in it live once. That depends on which of the cycle's
    /// functions are already on the chain, so a result is kept per function
    /// and those (the rest of the chain can't be reached again); calls go
    /// in name order and only a deeper one replaces the best: one answer,
    /// one chain, whatever the order of a set.
    pub fn depth(&self, root: &str, charges: &Charges<'_>) -> Walk {
        let mut also: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
        for (target, callers) in charges.only {
            for caller in *callers {
                if let (Some(caller), Some(target)) = (self.id(caller), self.funcs_id(target)) {
                    also.entry(caller).or_default().push(target);
                }
            }
        }
        let Some(root_id) = self.id(root) else {
            return Walk {
                bytes: 0,
                chain: vec![root.to_owned()],
                ..Walk::default()
            };
        };
        let mut walker = Walker {
            graph: self,
            charges,
            also,
            memo: HashMap::new(),
            on: vec![false; self.names.len()],
            cut: BTreeSet::new(),
            indirect: BTreeSet::new(),
        };
        let reach = walker.go(root_id);
        let names = |ids: &BTreeSet<Id>| ids.iter().map(|id| self.names[*id].to_owned()).collect();
        Walk {
            bytes: reach.bytes,
            chain: reach.chain,
            cut: names(&walker.cut),
            indirect: names(&walker.indirect),
        }
    }
}
