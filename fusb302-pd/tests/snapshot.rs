//! These positions drive baseline checks and fault reporting. A burst or an
//! extra read could misattribute a failure or acknowledge an interrupt.
use core::{
    pin::pin,
    task::{Context, Poll, Waker},
};
use embedded_hal_async::i2c::{ErrorKind, ErrorType, I2c, Operation};
use fusb302_pd::snapshot::{REGISTERS, snapshot};

// DS Table 16, in firmware observation order (POWER precedes MASK).
const ORDER: [u8; 13] = [
    0x01, 0x02, 0x03, 0x06, 0x07, 0x08, 0x09, 0x0b, 0x0a, 0x0e, 0x0f, 0x40, 0x41,
];

struct Bus {
    reads: usize,
    fail_at: Option<u8>,
}

impl ErrorType for Bus {
    type Error = ErrorKind;
}

impl I2c for Bus {
    async fn transaction(
        &mut self,
        address: u8,
        operations: &mut [Operation<'_>],
    ) -> Result<(), ErrorKind> {
        assert_eq!(address, 0x22); // DS Table 15, default variant.
        let [Operation::Write(pointer), Operation::Read(value)] = operations else {
            panic!("expected a register pointer and repeated START read (DS Figure 15)");
        };
        let register = ORDER[self.reads];
        self.reads += 1;
        assert_eq!(*pointer, [register]);
        assert_eq!(value.len(), 1);
        if self.fail_at == Some(register) {
            return Err(ErrorKind::Bus);
        }
        value[0] = !register;
        Ok(())
    }
}

#[test]
fn snapshot_preserves_order_and_stops_at_the_first_failed_register() {
    assert_eq!(REGISTERS, ORDER);
    for fail_at in ORDER.into_iter().map(Some).chain([None]) {
        let mut bus = Bus { reads: 0, fail_at };
        let result = {
            let Poll::Ready(result) =
                pin!(snapshot(&mut bus)).poll(&mut Context::from_waker(Waker::noop()))
            else {
                panic!("scripted reads complete immediately");
            };
            result
        };
        if let Some(register) = fail_at {
            let failure = result.unwrap_err();
            assert_eq!(failure.register, register);
            assert_eq!(failure.source, ErrorKind::Bus);
            assert_eq!(ORDER[bus.reads - 1], register);
        } else {
            assert_eq!(bus.reads, ORDER.len());
            assert_eq!(result.unwrap().values, ORDER.map(|register| !register));
        }
    }
}
