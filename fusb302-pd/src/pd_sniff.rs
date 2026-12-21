//! FUSB302 CC sampling for the passthrough sniffer, from STATUS0 reads the
//! caller made. The message log and its text are the library's, re-exported here.

pub use pd_protocol::pd_sniff::*;

use crate::register::status0::{ACTIVITY, BC_LVL, COMP};

/// Rp level from one STATUS0 sample with the sniffing port's own Rd removed.
/// BC_LVL thresholds 0.2/0.66/1.23 V separate the Type-C default/1.5 A/3 A vRd
/// ranges. `None` while BMC activity or COMP (line above the MDAC level, e.g.
/// open Rp) makes the sample unusable, or when BC_LVL reads below 0.2 V.
pub fn rp(status0: u8) -> Option<Rp> {
    if status0 & (ACTIVITY | COMP) != 0 {
        return None;
    }
    match status0 & BC_LVL {
        1 => Some(Rp::Default),
        2 => Some(Rp::Current1A5),
        3 => Some(Rp::Current3A0),
        _ => None,
    }
}

/// No BMC activity during the sample: BC_LVL/COMP describe the line (even
/// when `rp` is `None`, e.g. an open Rp after the sink detached).
pub fn quiet(status0: u8) -> bool {
    status0 & ACTIVITY == 0
}

/// Active CC (1 or 2) from one quiet STATUS0 sample per pin, measured with the
/// MDAC at 2.1 V and no Rd of the sniffing port. Active: Rd-loaded Rp, 0.2 V < CC <= 2.1 V.
/// The other pin must be quiet and either open Rp (COMP) or below 0.2 V.
/// Anything else, including activity on either pin, is ambiguous.
pub fn orientation(status0: [u8; 2]) -> Option<u8> {
    let active = |s: u8| s & (ACTIVITY | COMP) == 0 && s & BC_LVL != 0;
    let idle = |s: u8| s & ACTIVITY == 0 && (s & COMP != 0 || s & BC_LVL == 0);
    match (active(status0[0]), active(status0[1])) {
        (true, false) if idle(status0[1]) => Some(1),
        (false, true) if idle(status0[0]) => Some(2),
        _ => None,
    }
}

/// Active CC (1 or 2) from the meter's own ADC readings of CC1 and CC2, in mV,
/// with no Rd of the sniffing port. The same rule as [`orientation`], with a
/// margin around its 0.2 V and 2.1 V thresholds for the ADC's error:
/// active between 0.25 and 2.0 V, idle below 0.15 V or above 2.3 V.
/// `Some(0)`: both lines loaded alike (a source with Rp on both pins and a
/// sink with Rd on both), so only traffic can tell them apart.
pub fn orientation_mv(cc_mv: [u16; 2]) -> Option<u8> {
    let active = |mv: u16| (250..=2000).contains(&mv);
    let idle = |mv: u16| !(150..=2300).contains(&mv);
    match (active(cc_mv[0]), active(cc_mv[1])) {
        (true, true) => Some(0),
        (true, false) if idle(cc_mv[1]) => Some(1),
        (false, true) if idle(cc_mv[0]) => Some(2),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::orientation_mv;

    #[test]
    fn picks_the_loaded_line() {
        assert_eq!(orientation_mv([1680, 0]), Some(1));
        assert_eq!(orientation_mv([3300, 1560]), Some(2));
        assert_eq!(orientation_mv([1820, 1560]), Some(0));
        assert_eq!(orientation_mv([2150, 0]), None);
        assert_eq!(orientation_mv([0, 0]), None);
    }
}
