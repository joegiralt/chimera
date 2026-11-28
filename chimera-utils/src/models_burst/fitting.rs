// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::reverse_metrics::{rev_distance, rev_fails, rev_metrics, rev_resid};
use super::variants::{GATE_START, K, kv, variant};
use super::{RevM, Ty, Variant, render};
use crate::metrics::{Metrics, distance, ir_metrics, noise_band_rt60, residuals, verdict};
use crate::reference::read_wav;
use crate::stim::{CLICK_AT, click, lhs, noise_stim};
use crate::{Config, SR};
use chimera_core::dsp::reverb::ReverbType;
use rayon::prelude::*;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

// ── measuring and fitting ──

struct Ref {
    m: Metrics,
    rev: Option<RevM>,
    name: String,
}

fn load_ref(cfg: &Config, p: u32, ty: Ty) -> Result<Ref, String> {
    let path = cfg
        .refs
        .clone()
        .unwrap_or_else(|| cfg.out.join("refs/metrics.json"));
    let all: Value = serde_json::from_str(
        &std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?,
    )
    .map_err(|e| e.to_string())?;
    let v = &all[p.to_string()];
    let m = Metrics::from_json(v)?;
    let rev = if ty == Ty::Rev {
        let dir = path.parent().unwrap_or(Path::new("."));
        let (h, _) = read_wav(&dir.join(format!("p{p:02}_ir.wav")))?;
        Some(rev_metrics(&h, m.band_rt60_s))
    } else {
        None
    };
    Ok(Ref {
        m,
        rev,
        name: v["name"].as_str().unwrap_or("").to_string(),
    })
}

struct Meas {
    m: Metrics,
    rev: Option<RevM>,
}

/// `long`: the references' 20 s tails (2 s charge), for a long REGEN.
/// `x` through the real reverb of TYPE `t` at knobs `k` (the rest at
/// SMEAR 0 and RATE ½), as `devices::render_reverb` renders it.
fn fw_render(t: ReverbType, k: &K, x: &[f64]) -> Vec<f64> {
    let v = [
        "size", "time", "tone", "diffuse", "predelay", "smear", "rate", "shape", "damping",
    ]
    .map(|n| match n {
        "rate" => 0.5,
        _ => kv(k, n) as f32,
    });
    let x: Vec<f32> = x.iter().map(|&s| s as f32).collect();
    crate::devices::render_reverb(t, &v, &x)
        .into_iter()
        .map(f64::from)
        .collect()
}

fn measure(var: &Variant, k: &K, seeds: usize, long: bool) -> Meas {
    let ek = (var.ek)(k);
    let (cs, charge, tail) = if long {
        (20.0, 2.0, 20.0)
    } else {
        (4.0, 1.0, 3.0)
    };
    let c = click(cs);
    let go = |x: &[f64]| match var.fw {
        Some(t) => fw_render(t, k, x),
        None => render(&ek, x),
    };
    let (h, ys) = rayon::join(
        || go(&c),
        || {
            (0..seeds)
                .into_par_iter()
                .map(|s| go(&noise_stim(s as u32, charge, tail).0))
                .collect::<Vec<_>>()
        },
    );
    let rt = noise_band_rt60(&ys, (charge * SR) as usize);
    let h = &h[CLICK_AT..];
    let m = ir_metrics(&h[..h.len().min((3.0 * SR) as usize)], Some(&rt));
    let rev = (var.ty == Ty::Rev).then(|| rev_metrics(h, rt.bands));
    Meas { m, rev }
}

fn score(var: &Variant, m: &Meas, r: &Ref) -> f64 {
    match var.ty {
        Ty::Gate => distance(&residuals(&m.m, &r.m), false),
        Ty::Rev => rev_distance(&rev_resid(m.rev.as_ref().unwrap(), r.rev.as_ref().unwrap())),
    }
}

/// The Python fitters' search: an LHS sweep (2 seeds), then a sequential
/// pattern search (first improvement, 4 seeds) from the best `starts`.
fn fit_one(var: &Variant, p: u32, r: &Ref, start: Option<&K>) -> (K, Meas, f64) {
    let dims: Vec<&str> = var
        .dims
        .iter()
        .copied()
        .filter(|d| var.ty == Ty::Gate || *d != "time" || p == 47 || p == 48)
        .collect();
    let long = var.ty == Ty::Rev && p == 48;
    let base: K = if var.ty == Ty::Gate {
        GATE_START
            .iter()
            .map(|(n, v)| (n.to_string(), json!(v)))
            .collect()
    } else {
        var.dims
            .iter()
            .map(|n| (n.to_string(), json!(0.0)))
            .collect()
    };
    let mk = |u: &[f64]| {
        let mut k = base.clone();
        for (d, x) in dims.iter().zip(u) {
            k.insert(d.to_string(), json!(x));
        }
        k
    };
    // A polish (from earlier fits): fine steps on 16 seeds.
    let (cands, steps): (Vec<(f64, K)>, &[f64]) = match start {
        // The firmware from the model's fits: the search's steps, smaller.
        // `MODEL_POLISH`: the firmware's fits, polished as the model's.
        Some(k) if var.fw.is_some() && std::env::var_os("MODEL_POLISH").is_none() => {
            (vec![(0.0, k.clone())], &[0.05, 0.015, 0.005])
        }
        Some(k) => (vec![(0.0, k.clone())], &[0.012, 0.004]),
        None => {
            let mut c: Vec<(f64, K)> = lhs(var.sweep, dims.len(), p)
                .par_iter()
                .map(|u| {
                    let k = mk(u);
                    (score(var, &measure(var, &k, 2, long), r), k)
                })
                .collect();
            c.sort_by(|a, b| a.0.total_cmp(&b.0));
            c.truncate(var.starts);
            (c, &[0.08, 0.025, 0.008])
        }
    };
    let polish = std::env::var_os("MODEL_POLISH").is_some();
    let best = cands
        .par_iter()
        .map(|(_, k0)| {
            let mut bk = k0.clone();
            let mut bs = score(var, &measure(var, &bk, 4, long), r);
            for &st in steps {
                let seeds = match (start, st < 0.01) {
                    (Some(_), _) if var.fw.is_none() || polish => 16,
                    (_, true) => 8,
                    (_, false) => 4,
                };
                bs = score(var, &measure(var, &bk, seeds, long), r);
                let mut imp = true;
                while imp {
                    imp = false;
                    for d in &dims {
                        for s in [-st, st] {
                            let cur = kv(&bk, d);
                            let v = (cur + s).clamp(0.0, 1.0);
                            if v == cur {
                                continue;
                            }
                            let mut k = bk.clone();
                            k.insert(d.to_string(), json!(v));
                            let sc = score(var, &measure(var, &k, seeds, long), r);
                            if sc < bs - 1e-9 {
                                (bs, bk, imp) = (sc, k, true);
                            }
                        }
                    }
                }
            }
            (bs, bk)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap();
    let m = measure(var, &best.1, 16, long);
    let d = score(var, &m, r);
    (best.1, m, d)
}

fn pct(x: f64) -> String {
    format!("{:+.0}", x * 100.0)
}

/// `model-fit VARIANT PROG …`: fits, prints a line per program and the pass
/// count, writes `out/models/VARIANT.json`.
pub fn fit(cfg: &Config, name: &str, progs: &[u32]) -> Result<(), String> {
    let var = variant(name)?;
    // `MODEL_START=fits.json`: polish those fits instead of searching.
    let start: Option<Value> = match std::env::var_os("MODEL_START") {
        Some(p) => Some(
            serde_json::from_str(&std::fs::read_to_string(&p).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?,
        ),
        None => None,
    };
    let refs: Vec<(u32, Ref)> = progs
        .iter()
        .map(|&p| load_ref(cfg, p, var.ty).map(|r| (p, r)))
        .collect::<Result<_, _>>()?;
    let res: Vec<(u32, String, bool, bool, Value)> = refs
        .par_iter()
        .map(|(p, r)| {
            let k0 = start.as_ref().and_then(|s| s[&p.to_string()]["knobs"].as_object().cloned());
            let (k, m, d) = fit_one(&var, *p, r, k0.as_ref());
            let ek = format!("{:?}", (var.ek)(&k));
            let (line, pass, pass2) = match var.ty {
                Ty::Gate => {
                    let x = residuals(&m.m, &r.m);
                    let v = verdict(&x, false);
                    let (g, rg) = (m.m.gate.as_ref(), r.m.gate.as_ref());
                    let burst = match (g, rg) {
                        (Some(g), Some(rg)) => format!(
                            " cut {:+.0} slope {:+.0} peak {:+.0}",
                            g.cut_ms - rg.cut_ms,
                            g.body_slope_db_s - rg.body_slope_db_s,
                            g.peak_ms - rg.peak_ms
                        ),
                        _ => String::new(),
                    };
                    (
                        format!(
                            "rt {} pre {:+.1} c50 {:+.1} ned {} cen {}%{burst} {}",
                            x.band_rt60_rel[1..6]
                                .iter()
                                .map(|b| pct(b.unwrap_or(1.0)))
                                .collect::<Vec<_>>()
                                .join(" "),
                            x.predelay_ms,
                            x.c50_db,
                            x.ned_rel.map(pct).join("/"),
                            pct(x.centroid_rel),
                            v.to_json()
                        ),
                        v.all(),
                        v.all(),
                    )
                }
                Ty::Rev => {
                    let x = rev_resid(m.rev.as_ref().unwrap(), r.rev.as_ref().unwrap());
                    let regen = *p == 47 || *p == 48;
                    let f1 = rev_fails(&x, true);
                    let f2 = rev_fails(&x, regen);
                    (
                        format!(
                            "hit {:+.1}ms {:+.1}dB ramp {} on {}/{}% fall {:+.1} ned {} rt {} cen {}% fails {:?}",
                            x.hit_ms,
                            x.hit_db,
                            x.ramp.map(|v| format!("{v:+.1}")).join(" "),
                            pct(x.on[0]),
                            pct(x.on[1]),
                            x.fall,
                            x.ned.map(pct).join("/"),
                            x.rt.map(pct).join(" "),
                            pct(x.cen),
                            f2
                        ),
                        f1.is_empty(),
                        f2.is_empty(),
                    )
                }
            };
            println!("{name} #{p} {:22} d={d:.1} {line}", r.name);
            let j = json!({"knobs": k, "ek": ek, "distance": d, "line": line, "pass": pass, "pass_proposed": pass2});
            (*p, line, pass, pass2, j)
        })
        .collect();
    let n1 = res.iter().filter(|r| r.2).count();
    let n2 = res.iter().filter(|r| r.3).count();
    println!(
        "{name}: {n1}/{} pass (the Python verdict); {n2}/{} at the proposed metrics",
        res.len(),
        res.len()
    );
    let out: Map<String, Value> = res
        .into_iter()
        .map(|(p, _, _, _, j)| (p.to_string(), j))
        .collect();
    let tag = if start.is_some() { "_polish" } else { "" };
    let path: PathBuf = cfg.out.join(format!("models/{name}{tag}.json"));
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&Value::Object(out)).unwrap(),
    )
    .map_err(|e| e.to_string())
}

/// `model-compare A B PROG …` with `MODEL_START`: each program's start
/// knobs measured under variants `a` and `b` (16 seeds), side by side: a
/// model's gap from the firmware.
pub fn compare(cfg: &Config, a: &str, b: &str, progs: &[u32]) -> Result<(), String> {
    let (va, vb) = (variant(a)?, variant(b)?);
    let p = std::env::var_os("MODEL_START").ok_or("set MODEL_START")?;
    let start: Value =
        serde_json::from_str(&std::fs::read_to_string(&p).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    for &p in progs {
        let r = load_ref(cfg, p, va.ty)?;
        let k = start[&p.to_string()]["knobs"]
            .as_object()
            .cloned()
            .ok_or("no knobs")?;
        for (n, v) in [(a, &va), (b, &vb)] {
            if std::env::var_os("MODEL_IR").is_some() {
                let c = click(1.0);
                let h = match v.fw {
                    Some(t) => fw_render(t, &k, &c),
                    None => render(&(v.ek)(&k), &c),
                };
                let h: Vec<f32> = h.iter().map(|&x| x as f32).collect();
                let path = cfg.out.join(format!("models/ir_{n}_{p}.wav"));
                crate::reference::write_f32(&path, &h, SR as u32)?;
            }
            let m = measure(v, &k, 16, false);
            let x = residuals(&m.m, &r.m);
            println!(
                "#{p} {n:10} rt {} pre {:+.1} c50 {:+.1} ned {} cen {}%",
                x.band_rt60_rel[1..6]
                    .iter()
                    .map(|b| pct(b.unwrap_or(1.0)))
                    .collect::<Vec<_>>()
                    .join(" "),
                x.predelay_ms,
                x.c50_db,
                x.ned_rel.map(pct).join("/"),
                pct(x.centroid_rel)
            );
        }
    }
    Ok(())
}
