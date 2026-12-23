//! Observe the controller's own status reads without issuing extra I2C transfers.
use core::cell::{Cell, RefCell};

use embassy_time::Instant;
use embedded_hal_async::i2c::{ErrorType, I2c, Operation};
use fusb302_driver::{Status, cc::Dac, tx::GatedBus};
use fusb302_wire::arbitration::SinkTx;

pub(super) struct Level {
    classifier: RefCell<Option<SinkTx>>,
    permits: Cell<bool>,
    pub overridden: Cell<bool>,
}

impl Level {
    pub fn new(code: u8, stale: bool) -> Self {
        Self {
            classifier: RefCell::new(Dac::new(code).map(|mdac| SinkTx::comparator(mdac, stale))),
            permits: Cell::new(false),
            overridden: Cell::new(false),
        }
    }

    pub fn configure(&self, code: u8, stale: bool) {
        self.classifier
            .replace(Dac::new(code).map(|mdac| SinkTx::comparator(mdac, stale)));
        self.permits.set(false);
    }

    pub fn forget(&self) {
        if let Some(rule) = self.classifier.borrow_mut().as_mut() {
            rule.forget();
        }
        self.permits.set(false);
    }

    /// VBUS is the engine's business: a PPS contract can be below the
    /// controller's own threshold.
    pub fn observe(&self, status: Status) -> bool {
        let allowed = self
            .classifier
            .borrow_mut()
            .as_mut()
            .is_some_and(|rule| rule.qualify(status, true, Instant::now().as_millis()));
        self.permits.set(allowed);
        allowed
    }

    pub fn permits(&self) -> bool {
        self.permits.get()
    }

    pub fn note_submission(&self, started: bool) {
        self.overridden.set(
            started
                && self
                    .classifier
                    .borrow()
                    .as_ref()
                    .is_some_and(SinkTx::overridden),
        );
        self.forget();
    }
}

#[derive(Clone)]
pub(super) struct Tap<'a, B> {
    pub bus: B,
    /// None outside of a session.
    pub level: Option<&'a Level>,
}

impl<B> Tap<'_, B> {
    pub fn plain(bus: B) -> Self {
        Self { bus, level: None }
    }
}

impl<B: ErrorType> ErrorType for Tap<'_, B> {
    type Error = B::Error;
}

impl<B: I2c> I2c for Tap<'_, B> {
    async fn transaction(
        &mut self,
        address: u8,
        operations: &mut [Operation<'_>],
    ) -> Result<(), Self::Error> {
        self.bus.transaction(address, operations).await?;
        if let Some(level) = self.level
            && let [Operation::Write(pointer), Operation::Read(bytes)] = operations
        {
            // DS Tables 35–39: IRQ evidence can reveal activity between two
            // otherwise idle samples. Never carry a stale timer across it.
            let (status0, status1) = match (&**pointer, &**bytes) {
                ([0x3e], &[a, b, s0, s1, main]) => {
                    if a | b | main != 0 {
                        level.forget();
                    }
                    (s0, s1)
                }
                ([0x40], &[s0, s1]) => (s0, s1),
                _ => return Ok(()),
            };
            level.observe(Status { status0, status1 });
        }
        Ok(())
    }
}

impl<B: GatedBus> GatedBus for Tap<'_, B> {
    async fn gated_write(
        &mut self,
        address: u8,
        register: u8,
        allow: impl FnOnce(Status) -> bool,
        bytes: &[u8],
    ) -> Result<bool, Self::Error> {
        self.bus.gated_write(address, register, allow, bytes).await
    }
}
