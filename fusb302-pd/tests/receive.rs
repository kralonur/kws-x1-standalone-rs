//! An ignored chunk must neither hide a coalesced GoodCRC nor excuse a bad CRC.
use core::{
    pin::pin,
    task::{Context, Poll, Waker},
};
use embedded_hal_async::i2c::{ErrorKind, ErrorType, I2c, Operation};
use fusb302_pd::service::{Error, Outcome, Receiver};
use fusb302_wire::FrameError;

// DS Tables 35–42: individual latch reads, STATUS1, then FIFO prefix and tail.
struct Bus(&'static [(u8, &'static [u8])]);
impl ErrorType for Bus {
    type Error = ErrorKind;
}
impl I2c for Bus {
    async fn transaction(
        &mut self,
        address: u8,
        ops: &mut [Operation<'_>],
    ) -> Result<(), ErrorKind> {
        assert_eq!(address, 0x22); // DS Table 15, default variant.
        let [Operation::Write(pointer), Operation::Read(out)] = ops else {
            panic!("expected a register read")
        };
        let Some((&(register, bytes), rest)) = self.0.split_first() else {
            return Err(ErrorKind::Bus);
        };
        assert_eq!(*pointer, [register]);
        out.copy_from_slice(bytes);
        self.0 = rest;
        Ok(())
    }
}

fn poll(rx: &mut Receiver, bus: &mut Bus) -> Result<Outcome, Error<ErrorKind>> {
    let Poll::Ready(outcome) = pin!(rx.poll(bus)).poll(&mut Context::from_waker(Waker::noop()))
    else {
        panic!("scripted reads complete immediately")
    };
    outcome
}

#[test]
fn ignored_chunk_keeps_the_next_fifo_boundary_only_with_valid_crc() {
    // PD Table 6.57: request chunk 10, followed by a GoodCRC. CRCs from zlib.
    let mut bus = Bus(&[
        (0x3e, &[4]),
        (0x3f, &[1]),
        (0x42, &[0x10]),
        (0x41, &[8]),
        (0x43, &[0xe0, 0x81, 0x90]),
        (0x43, &[0, 0xd4]),
        (0x43, &[0, 0, 0x22, 0xdc, 0xa8, 0x3f]),
        (0x3e, &[0]),
        (0x3f, &[0]),
        (0x42, &[0]),
        (0x41, &[8]),
        (0x43, &[0xe0, 0xc1, 0]),
        (0x43, &[0xf0, 0xf4, 0x38, 0x93]),
        (0x3e, &[0]),
        (0x3f, &[0]),
        (0x42, &[0]),
        (0x41, &[8]),
        (0x43, &[0xe0, 0x81, 0x90]),
        (0x43, &[0, 0xd4]),
        (0x43, &[0, 0, 0x23, 0xdc, 0xa8, 0x3f]),
    ]);
    let mut rx = Receiver::for_spr_boundary();
    assert_eq!(poll(&mut rx, &mut bus), Ok(Outcome::IgnoredChunk));
    assert_eq!(rx.take_acknowledged(), [4, 1, 0x10]);
    let Ok(Outcome::Packet(packet)) = poll(&mut rx, &mut bus) else {
        panic!("missing GoodCRC")
    };
    assert_eq!(packet.frame().header(), 0xc1);
    assert_eq!(poll(&mut rx, &mut bus), Err(Error::Fifo(FrameError::Crc)));
    assert!(rx.halted());
    assert!(bus.0.is_empty());
}

#[test]
fn sniffer_metadata_preserves_address_and_extended_frame_boundaries() {
    // Identical Source_Capabilities bytes at SOP and SOP', then an extended
    // SOP Chunk with the same type code. CRCs from zlib, excluding the token.
    let mut bus = Bus(&[
        (0x3e, &[0]),
        (0x3f, &[0]),
        (0x42, &[0x10]),
        (0x41, &[8]),
        (0x43, &[0xe0, 0x81, 0x10]),
        (0x43, &[0x2c, 0x91, 1, 0, 0x5c, 2, 0xe0, 0x0b]),
        (0x3e, &[0]),
        (0x3f, &[0]),
        (0x42, &[0]),
        (0x41, &[8]),
        (0x43, &[0xc0, 0x81, 0x10]),
        (0x43, &[0x2c, 0x91, 1, 0, 0x5c, 2, 0xe0, 0x0b]),
        (0x3e, &[0]),
        (0x3f, &[0]),
        (0x42, &[0]),
        (0x41, &[8]),
        (0x43, &[0xe0, 0x81, 0x90]),
        (0x43, &[2, 0x80]),
        (0x43, &[1, 2, 0xa8, 0xc2, 1, 9]),
    ]);
    let mut rx = Receiver::for_sniffer();
    for is_offer in [true, false, false] {
        let Ok(Outcome::Packet(packet)) = poll(&mut rx, &mut bus) else {
            panic!("missing checked packet")
        };
        let frame = packet.frame();
        assert_eq!(packet.header(), frame.header());
        assert_eq!(packet.data(), frame.data());
        assert_eq!(packet.source_capabilities().is_ok(), is_offer);
        if let Ok(objects) = packet.source_capabilities() {
            assert!(objects.eq(frame.source_capabilities().unwrap()));
        }
    }
}

#[test]
fn partial_interrupt_read_preserves_evidence_and_halts() {
    let mut bus = Bus(&[(0x3e, &[4]), (0x3f, &[1])]);
    let mut rx = Receiver::for_spr_boundary();
    assert_eq!(
        poll(&mut rx, &mut bus),
        Err(Error::Bus {
            register: 0x42,
            source: ErrorKind::Bus
        })
    );
    assert_eq!(rx.take_acknowledged(), [4, 1, 0]);
    assert_eq!(poll(&mut rx, &mut bus), Err(Error::Halted));
}
