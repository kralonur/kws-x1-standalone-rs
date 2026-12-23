//! Answering as the cable plug, for a port whose own plug sits in the source.
use fusb302_driver::Sop;
use fusb302_wire::Frame;

use crate::header::{self, vdm};

const REPLY_BYTES: usize = 2 + 5 * 4;

pub(super) struct Plug {
    /// ID Header, Cert Stat, Product and Cable VDO (USB PD Figure 6.5).
    vdos: [u32; 4],
    id: u8,
}

impl Plug {
    pub fn new(vdos: [u32; 4]) -> Self {
        Self { vdos, id: 0 }
    }

    /// The Discover Identity ACK that `frame` asks for. Everything else only gets its
    /// GoodCRC, as from a cable without modes.
    pub fn answer(&mut self, frame: &Frame<'_>) -> Option<[u8; REPLY_BYTES]> {
        let request = frame.header();
        if frame.sop() != Sop::Cable || request & header::POWER_ROLE != 0 {
            return None;
        }
        // A cable Soft_Reset restarts the plug's MessageID (USB PD section 7.7).
        if request & header::KIND_COUNT == header::control::SOFT_RESET {
            self.id = 0;
        }
        let vdm = u32::from_le_bytes(*frame.data().first_chunk()?);
        let asked = request & header::KIND_COUNT
            == header::objects(1) | header::data::VENDOR_DEFINED
            && vdm >> 16 == vdm::PD_SID
            && vdm & (vdm::STRUCTURED | vdm::POSITION_TYPE_COMMAND)
                == vdm::STRUCTURED | vdm::DISCOVER_IDENTITY;
        asked.then(|| self.identity(request, vdm))
    }

    fn identity(&self, request: u16, vdm: u32) -> [u8; REPLY_BYTES] {
        let header = header::data::VENDOR_DEFINED
            | request & header::SPEC_REVISION
            | header::POWER_ROLE
            | header::message_id(self.id.into())
            | header::objects(5);
        let ack = vdm & !vdm::COMMAND_TYPE | vdm::ACK;
        let mut reply = [0; REPLY_BYTES];
        reply[..2].copy_from_slice(&header.to_le_bytes());
        let objects = core::iter::once(ack).chain(self.vdos);
        for (slot, object) in reply[2..].as_chunks_mut::<4>().0.iter_mut().zip(objects) {
            *slot = object.to_le_bytes();
        }
        reply
    }

    pub fn acknowledged(&mut self) {
        self.id = (self.id + 1) & 7;
    }
}
