//! USB PD Message Header fields and message types (USB PD §6.2.1, Table 6.2),
//! and the Structured VDM Header.

/// Message Type, bits 4:0.
pub const MESSAGE_TYPE: u16 = 0x001f;
/// Port Data Role (SOP), bit 5.
pub const DATA_ROLE: u16 = 0x0020;
/// Specification Revision, bits 7:6.
pub const SPEC_REVISION: u16 = 0x00c0;
/// Port Power Role (SOP) or Cable Plug (SOP'/SOP''), bit 8.
pub const POWER_ROLE: u16 = 0x0100;
/// MessageID, bits 11:9.
pub const MESSAGE_ID: u16 = 0x0e00;
/// Number of Data Objects, bits 14:12.
pub const OBJECT_COUNT: u16 = 0x7000;
/// Extended, bit 15.
pub const EXTENDED: u16 = 0x8000;

/// Message kind: Extended plus Message Type.
pub const KIND: u16 = EXTENDED | MESSAGE_TYPE;
/// Message kind and Number of Data Objects, ignoring roles, revision and ID.
pub const KIND_COUNT: u16 = EXTENDED | OBJECT_COUNT | MESSAGE_TYPE;
/// Number of Data Objects plus Message Type; Extended is not compared.
pub const COUNT_TYPE: u16 = OBJECT_COUNT | MESSAGE_TYPE;
/// Every field except MessageID.
pub const WITHOUT_ID: u16 = !MESSAGE_ID;
/// Every field except MessageID and Specification Revision.
pub const WITHOUT_ID_REVISION: u16 = !(MESSAGE_ID | SPEC_REVISION);

/// Specification Revision field values (Table 6.2): 01b is Revision 2.0,
/// 10b is Revision 3.x.
pub const REVISION_2: u8 = 0b01;
pub const REVISION_3: u8 = 0b10;

/// A Specification Revision field value in place.
pub const fn revision(revision: u8) -> u16 {
    (revision as u16) << 6
}

/// A MessageID in place.
pub const fn message_id(id: u16) -> u16 {
    id << 9
}

/// A Number of Data Objects in place.
pub const fn objects(count: u16) -> u16 {
    count << 12
}

/// Control Message types (USB PD Table 6.4).
pub mod control {
    pub const GOOD_CRC: u16 = 0x01;
    pub const ACCEPT: u16 = 0x03;
    pub const REJECT: u16 = 0x04;
    pub const SOFT_RESET: u16 = 0x0d;
    pub const NOT_SUPPORTED: u16 = 0x10;
    pub const GET_STATUS: u16 = 0x12;
    pub const GET_PPS_STATUS: u16 = 0x14;
}

/// Data Message types (USB PD Table 6.5).
pub mod data {
    pub const SOURCE_CAPABILITIES: u16 = 0x01;
    pub const REQUEST: u16 = 0x02;
    pub const SINK_CAPABILITIES: u16 = 0x04;
    pub const ALERT: u16 = 0x06;
    /// EPR_Request carries an RDO and PDO copy; EPR_Mode carries one mode DO.
    pub const EPR_REQUEST: u16 = 0x09;
    pub const EPR_MODE: u16 = 0x0a;
    pub const REVISION: u16 = 0x0c;
    pub const VENDOR_DEFINED: u16 = 0x0f;
}

/// Extended Message types (USB PD Table 6.56), used with [`EXTENDED`].
pub mod extended {
    pub const STATUS: u16 = 0x02;
    pub const GET_MANUFACTURER_INFO: u16 = 0x06;
    pub const PPS_STATUS: u16 = 0x0c;
    pub const SINK_CAPABILITIES_EXTENDED: u16 = 0x0f;

    /// Extended Message Header fields (USB PD Table 6.57).
    pub mod header {
        /// Chunked, bit 15.
        pub const CHUNKED: u16 = 0x8000;
        /// Reserved, bit 9: the receiver ignores it.
        pub const RESERVED: u16 = 0x0200;
    }
}

/// Structured VDM Header fields (USB PD Table 6.33): the first Data Object of
/// a Vendor_Defined Message.
pub mod vdm {
    /// The PD SID, the SVID of the Discover Identity and Discover SVIDs
    /// commands (bits 31:16).
    pub const PD_SID: u32 = 0xff00;
    /// VDM Type, bit 15: Structured VDM.
    pub const STRUCTURED: u32 = 0x8000;
    /// Structured VDM Version, Major (bits 14:13) and Minor (bits 12:11).
    pub const VERSION: u32 = 0x7800;
    pub const VERSION_1_0: u32 = 0x0000;
    pub const VERSION_2_0: u32 = 0x2000;
    pub const VERSION_2_1: u32 = 0x2800;
    /// Object Position (10:8), Command Type (7:6), Reserved (5) and Command (4:0).
    pub const POSITION_TYPE_COMMAND: u32 = 0x07ff;
    /// Command Type, bits 7:6, and its ACK value.
    pub const COMMAND_TYPE: u32 = 0xc0;
    pub const ACK: u32 = 0x40;
    /// Command, bits 4:0.
    pub const COMMAND: u32 = 0x1f;
    pub const DISCOVER_IDENTITY: u32 = 1;
    pub const DISCOVER_SVIDS: u32 = 2;
    pub const DISCOVER_MODES: u32 = 3;
}
