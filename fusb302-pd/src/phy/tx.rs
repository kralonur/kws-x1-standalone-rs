//! Convert protocol addresses to controller ordered sets.
use fusb302_driver::Sop as Address;
use pd_protocol::pd_rx::Sop;

// PD Table 6.2: MessageID occupies bits 11:9.
const MESSAGE_ID_SHIFT: u32 = 9;
const MESSAGE_ID_MASK: u16 = 7;

pub(super) fn header_id(header: u16) -> u16 {
    (header >> MESSAGE_ID_SHIFT) & MESSAGE_ID_MASK
}

pub(super) fn wire_sop(sop: Sop) -> Address {
    match sop {
        Sop::Partner => Address::Partner,
        Sop::Cable => Address::Cable,
        Sop::CableDoublePrime => Address::CableDoublePrime,
        Sop::Debug => Address::Debug,
        Sop::DebugDoublePrime => Address::DebugDoublePrime,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::header;
    use fusb302_driver::{Sop, register::interrupta};
    use fusb302_wire::transport::Pending as PendingTx;

    #[test]
    fn only_matching_goodcrc_can_acknowledge_and_duplicates_keep_the_origin() {
        // USB PD header: power-role bit 8, revision bits 7:6 and data-role bit 5.
        const ROLES_AND_REVISION: u16 = (1 << 8) | (2 << 6) | (1 << 5);
        // Cover all per-channel MessageIDs; roles/revision do not change identity.
        for sop in [Sop::Partner, Sop::Cable, Sop::CableDoublePrime] {
            for id in 0..=MESSAGE_ID_MASK {
                let mut tx = PendingTx::new(sop, id << MESSAGE_ID_SHIFT, 0);
                let role = if sop == Sop::Partner {
                    0
                } else {
                    header::POWER_ROLE
                };
                let goodcrc = (id << MESSAGE_ID_SHIFT) | header::control::GOOD_CRC | role;
                let wrong_id = (((id + 1) & MESSAGE_ID_MASK) << MESSAGE_ID_SHIFT)
                    | header::control::GOOD_CRC
                    | role;
                assert!(!tx.acknowledge(sop, wrong_id, || panic!(
                    "unmatched ACK must not sample time"
                )));
                for other in [Sop::Partner, Sop::Cable, Sop::CableDoublePrime] {
                    if other != sop {
                        assert!(!tx.acknowledge(other, goodcrc, || panic!(
                            "unmatched SOP must not sample time"
                        )));
                    }
                }
                assert!(!tx.acknowledge(
                    sop,
                    (id << MESSAGE_ID_SHIFT) | header::control::SOFT_RESET,
                    || panic!("non-GoodCRC must not sample time")
                ));
                assert!(tx.observe_irq(interrupta::I_TXSENT));
                assert_eq!(tx.confirmed_at(0, 0), None);
                assert!(tx.acknowledge(sop, goodcrc, || 20));
                assert!(tx.acknowledge(sop, goodcrc | ROLES_AND_REVISION, || 30));
                assert_eq!(tx.confirmed_at(30, 0), Some(20));
            }
        }
    }

    // A local plug reply reverses the normal cable direction. Neither a
    // same-direction GoodCRC nor contradictory retry evidence can complete it.
    #[test]
    fn plug_reply_requires_a_port_ack_and_consistent_interrupts() {
        let mut tx = PendingTx::new(Sop::Cable, header::POWER_ROLE, 0);
        let ack = header::control::GOOD_CRC;
        assert!(!tx.acknowledge(Sop::Cable, ack | header::POWER_ROLE, || 1));
        assert!(tx.acknowledge(Sop::Cable, ack, || 2));
        assert!(!tx.observe_irq(interrupta::I_RETRYFAIL));
        assert_eq!(
            tx.confirmed_at(30, fusb302_driver::register::status1::TX_EMPTY),
            None
        );
    }

    #[test]
    fn own_soft_reset_requires_control_encoding_and_message_id_zero() {
        for sop in [Sop::Partner, Sop::Cable, Sop::CableDoublePrime] {
            assert!(PendingTx::new(sop, header::control::SOFT_RESET, 0).reset_with_zero_id());
            for id in 1..=MESSAGE_ID_MASK {
                assert!(
                    !PendingTx::new(
                        sop,
                        (id << MESSAGE_ID_SHIFT) | header::control::SOFT_RESET,
                        0
                    )
                    .reset_with_zero_id()
                );
            }
            // Data-object count one, then extended bit set: neither is a control reset.
            for non_control in [1 << 12, 1 << 15] {
                assert!(
                    !PendingTx::new(sop, non_control | header::control::SOFT_RESET, 0)
                        .reset_with_zero_id()
                );
            }
        }
    }
}
