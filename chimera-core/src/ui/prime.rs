// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::addr::{BlockRef, ParamAddr};
use crate::mod_path::RegistryError;

use super::fmt::FmtBuf;
#[cfg(feature = "midi-map")]
use super::learn;

/// The address MIX+PLUS primes for a slot's `addr` (Decisions table): an
/// A stage's time primes the slot's TIME, S its LEVEL; the rest themselves.
pub(super) fn prime_target(addr: ParamAddr) -> ParamAddr {
    use crate::params::EnvParams as E;
    match (addr.block, addr.param) {
        (BlockRef::Env(_), E::ATTACK | E::DECAY | E::RELEASE | E::HOLD) => {
            ParamAddr::new(addr.block, E::TIME)
        }
        (BlockRef::Env(_), E::SUSTAIN) => ParamAddr::new(addr.block, E::LEVEL),
        (BlockRef::Out, crate::params::OutParams::VCA_VEL) => crate::modulation::VCA,
        _ => addr,
    }
}

/// The outcome of the last MIX+PLUS attempt on a parameter page (or a
/// jack's turn that skipped a source in use), shown in
/// the focus band in place of the value readout (on BigViz pages, which
/// have no focus band, as a line at the top of the viz) until the next encoder,
/// button or page change — no timer, matching the focus band's own rule
/// (private issue #21).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimeStatus {
    /// The parameter was not yet a mod destination; it is now.
    Added,
    /// The parameter was already primed.
    AlreadyRouted,
    /// The parameter's spec is not modulatable (ADR 0010).
    NotModulatable,
    /// The registry is at `MAX_REGISTRY_DESTS`, the matrix capacity.
    Full,
    /// FM3 IN or QM IN passed a source whose cell another route holds.
    SourceInUse,
    /// MIDI learn, armed (`None`: nothing heard) or just done.
    #[cfg(feature = "midi-map")]
    Learn(Option<learn::LearnNote>),
}

impl PrimeStatus {
    /// A MIX+PLUS outcome's word(s); learn's are `text`'s.
    pub fn label(self) -> &'static str {
        match self {
            PrimeStatus::Added => "ADDED",
            PrimeStatus::AlreadyRouted => "ALREADY ROUTED",
            PrimeStatus::NotModulatable => "NOT MODULATABLE",
            PrimeStatus::Full => "MATRIX FULL",
            PrimeStatus::SourceInUse => "SOURCE IN USE",
            #[cfg(feature = "midi-map")]
            PrimeStatus::Learn(_) => "",
        }
    }

    /// The band's words on the cell labelled `label`.
    #[cfg_attr(
        not(feature = "midi-map"),
        expect(unused_variables, reason = "only the MIDI MAP's label reads it")
    )]
    pub fn text(self, label: &str) -> FmtBuf {
        let mut b = FmtBuf::new();
        match self {
            #[cfg(feature = "midi-map")]
            PrimeStatus::Learn(Some(n)) => n.text(label, &mut b),
            #[cfg(feature = "midi-map")]
            PrimeStatus::Learn(None) => learn::armed_text(label, &mut b),
            s => {
                let _ = core::fmt::Write::write_str(&mut b, s.label());
            }
        }
        b
    }
}

impl From<RegistryError> for PrimeStatus {
    fn from(e: RegistryError) -> Self {
        match e {
            RegistryError::NotModulatable => PrimeStatus::NotModulatable,
            RegistryError::Full => PrimeStatus::Full,
            // A permanent column: always there.
            RegistryError::Fixed => PrimeStatus::AlreadyRouted,
        }
    }
}
