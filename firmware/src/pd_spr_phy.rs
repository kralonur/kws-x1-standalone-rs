//! What the FUSB302 session needs to know about this board.
use fusb302_pd::{
    port::{Board, Inspection},
    register::switches0,
};

/// ID Header VDO (USB PD Table 6.34): Passive Cable (bits 29:27 = 011b),
/// USB Type-C plug (bits 22:21 = 11b), unassigned VID FFFFh (section 6.1.5).
const EMARKER_ID_HEADER: u32 = 0x1860_ffff;
/// Cert Stat VDO (Table 6.38): no XID.
const EMARKER_CERT_STAT: u32 = 0;
/// Product VDO (Table 6.39): PID 0, bcdDevice 0.
const EMARKER_PRODUCT: u32 = 0;
/// Passive Cable VDO (Table 6.45): USB Type-C to Type-C (bits 19:18 = 10b),
/// under 10 ns latency (bits 16:13 = 0001b), 20 V maximum (bits 10:9 = 00b),
/// 5 A (bits 6:5 = 10b), USB 2.0 only (bits 2:0 = 000b); not EPR capable.
const EMARKER_CABLE: u32 = 0x0008_2040;

/// Owner-approved, as the source firmware did: with the meter's plug in the
/// charger, the plug is the cable, and it answers as a 5 A passive cable so
/// the charger offers its 5 A objects. Board rating: "4-30V 0-12A".
pub const EMARKER: [u32; 4] = [
    EMARKER_ID_HEADER,
    EMARKER_CERT_STAT,
    EMARKER_PRODUCT,
    EMARKER_CABLE,
];

/// The powered Rd acts like about 2.9 kΩ, so 180 µA (SinkTxNG) and 330 µA (SinkTxOK)
/// give 0.52 V and 0.96 V. MDAC code 17 is 0.756 V (DS Table 20).
const SINK_TX_OK: u8 = 17;
/// With VCONN on CC2 its Rd is off, and another resistor of 5.1 to 6.7 kΩ is left on
/// CC1: 0.92-1.21 V against 1.68-2.21 V. Code 32 is 1.386 V.
const INSPECTION_SINK_TX_OK: u8 = 32;

pub const BOARD: Board = Board {
    baseline: crate::pd_cc::EXPECTED,
    measure: crate::pd_sniff::MEASURE,
    sink_tx_ok: SINK_TX_OK,
    // Owner-approved: a charger that never permits anything is asked anyway.
    stale_sink_tx_ng: true,
    // Owner-approved direct CC2 VCONN diagnostic; no role negotiation added.
    // VCONN on CC2 while the measure block watches CC1 (DS Table 18).
    inspection: Inspection {
        pin: 1,
        switches0: switches0::VCONN_CC2 | switches0::MEAS_CC1,
        sink_tx_ok: INSPECTION_SINK_TX_OK,
    },
};
