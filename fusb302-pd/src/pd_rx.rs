//! FUSB302 RX FIFO framing: one SOP* token byte, then the wire bytes (header,
//! data, CRC). The token gives the address; everything after it is decoded by
//! the controller-neutral `pd_protocol::pd_rx`, re-exported here.
//! Extended reception stays opt-in exactly as in the library.

pub use pd_protocol::pd_rx::*;

/// Decode the 3-bit SOP* address code (`token >> 5`) from an FUSB302 RX FIFO
/// token byte (DS Table 42).
pub fn sop_from_code(code: u8) -> Result<Sop, Error> {
    use fusb302_driver::Sop as Wire;
    Ok(match Wire::from_code(code).ok_or(Error::InvalidToken)? {
        Wire::Partner => Sop::Partner,
        Wire::Cable => Sop::Cable,
        Wire::CableDoublePrime => Sop::CableDoublePrime,
        Wire::Debug => Sop::Debug,
        Wire::DebugDoublePrime => Sop::DebugDoublePrime,
    })
}

/// Explicitly selected extended reception, as [`decode_wire_with`].
pub(crate) fn decode_with(
    bytes: &[u8],
    cable: bool,
    partner: bool,
) -> Result<(Frame<'_>, usize), Error> {
    if bytes.len() < 3 {
        return Err(Error::Truncated);
    }
    let (frame, consumed) =
        decode_wire_with(sop_from_code(bytes[0] >> 5)?, &bytes[1..], cable, partner)?;
    Ok((frame, consumed + 1))
}
