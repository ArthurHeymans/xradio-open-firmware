//! CW1200-compatible Wireless Station Management wire protocol.
//!
//! This module deliberately contains no XR819 hardware policy. It describes
//! only the byte-level ABI presented to the Linux `cw1200` driver.
//!
//! Upstream `wsm_cmd_send()` pads every command by four bytes ("buggy SPI
//! on CW1200"), so request parsers take the length they need and ignore any
//! bytes after it.

use core::fmt;
use zerocopy::byteorder::little_endian::{U16, U32};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

pub const HEADER_LEN: usize = 4;
/// The firmware is ready; buffer geometry and capabilities.
pub const STARTUP_IND_ID: u16 = 0x0801;
/// A scan has finished.
pub const SCAN_COMPLETE_IND_ID: u16 = 0x0806;
/// XR819 open firmware only, not a vendor WSM capability.
pub const CAP_PEER_HT: u16 = 1 << 15;
/// HT capabilities of a peer (open firmware only).
pub const MIB_ID_PEER_HT: u16 = 0xff49;
/// Set the MAC address and other device configuration.
pub const CONFIGURATION_REQ_ID: u16 = 0x0009;
pub const CONFIGURATION_RESP_ID: u16 = 0x0409;
/// Reset an interface or link.
pub const RESET_REQ_ID: u16 = 0x000a;
pub const RESET_RESP_ID: u16 = 0x040a;
/// Read a MIB value.
pub const READ_MIB_REQ_ID: u16 = 0x0005;
pub const READ_MIB_RESP_ID: u16 = 0x0405;
/// Write a MIB value.
pub const WRITE_MIB_REQ_ID: u16 = 0x0006;
pub const WRITE_MIB_RESP_ID: u16 = 0x0406;
/// Start a scan.
pub const START_SCAN_REQ_ID: u16 = 0x0007;
/// Stop a running scan.
pub const STOP_SCAN_REQ_ID: u16 = 0x0008;
/// Set the power-save mode.
pub const SET_PM_REQ_ID: u16 = 0x0010;
/// Update the information elements of beacons or probe responses.
pub const UPDATE_IE_REQ_ID: u16 = 0x001b;
/// A power-save mode change has completed.
pub const SET_PM_COMPLETE_IND_ID: u16 = 0x0809;
pub const START_SCAN_RESP_ID: u16 = 0x0407;
/// Transmit a frame.
pub const TX_REQ_ID: u16 = 0x0004;
pub const TX_CONFIRM_ID: u16 = 0x0404;
/// Several transmit confirmations in one message.
pub const MULTI_TX_CONFIRM_ID: u16 = 0x041e;
/// Join a BSS.
pub const JOIN_REQ_ID: u16 = 0x000b;
pub const JOIN_RESP_ID: u16 = 0x040b;
/// Install a key.
pub const ADD_KEY_REQ_ID: u16 = 0x000c;
pub const ADD_KEY_RESP_ID: u16 = 0x040c;
/// Remove a key.
pub const REMOVE_KEY_REQ_ID: u16 = 0x000d;
pub const REMOVE_KEY_RESP_ID: u16 = 0x040d;
/// A join has completed.
pub const JOIN_COMPLETE_IND_ID: u16 = 0x080f;
/// Switch to another channel.
pub const SWITCH_CHANNEL_REQ_ID: u16 = 0x0016;
/// A channel switch has completed.
pub const SWITCH_CHANNEL_IND_ID: u16 = 0x080a;
/// Set BSS parameters such as the AID and beacon interval.
pub const SET_BSS_PARAMS_REQ_ID: u16 = 0x0011;
pub const SET_BSS_PARAMS_RESP_ID: u16 = 0x0411;
/// Set the parameters of a transmit queue.
pub const TX_QUEUE_PARAMS_REQ_ID: u16 = 0x0012;
pub const TX_QUEUE_PARAMS_RESP_ID: u16 = 0x0412;
/// Set the EDCA parameters of the access categories.
pub const EDCA_PARAMS_REQ_ID: u16 = 0x0013;
/// Start an access point or IBSS.
pub const START_REQ_ID: u16 = 0x0017;
/// Enable or disable beacon transmission.
pub const BEACON_TRANSMIT_REQ_ID: u16 = 0x0018;
/// Map a peer station to a link ID.
pub const MAP_LINK_REQ_ID: u16 = 0x001c;
/// Transmission is suspended or resumed, for power save.
pub const SUSPEND_RESUME_IND_ID: u16 = 0x080c;
pub const EDCA_PARAMS_RESP_ID: u16 = 0x0413;
/// A received frame.
pub const RECEIVE_IND_ID: u16 = 0x0804;

pub const STATUS_SUCCESS: u32 = 0;
pub const STATUS_FAILURE: u32 = 1;
/// Transmit power.
pub const MIB_ID_DOT11_CURRENT_TX_POWER_LEVEL: u16 = 0x0006;
/// A template frame: beacon, probe response and others.
pub const MIB_ID_TEMPLATE_FRAME: u16 = 0x1002;
/// Receive filter flags.
pub const MIB_ID_RX_FILTER: u16 = 0x1003;
/// Beacon information elements to watch for changes.
pub const MIB_ID_BEACON_FILTER_TABLE: u16 = 0x1004;
/// Beacon filtering and beacon-loss detection.
pub const MIB_ID_BEACON_FILTER_ENABLE: u16 = 0x1005;
/// Signal thresholds for signal indications.
pub const MIB_ID_RCPI_RSSI_THRESHOLD: u16 = 0x1009;
/// TIDs allowed for BlockAck sessions, in each direction.
pub const MIB_ID_BLOCK_ACK_POLICY: u16 = 0x100e;
/// Association parameters, including the peer's minimum MPDU start spacing.
pub const MIB_ID_SET_ASSOCIATION_MODE: u16 = 0x1010;
/// U-APSD parameters.
pub const MIB_ID_SET_UAPSD_INFORMATION: u16 = 0x1013;
/// Receive frames from other BSSes.
pub const MIB_ID_DISABLE_BSSID_FILTER: u16 = 0x1026;
/// Multicast addresses to receive.
pub const MIB_ID_GROUP_ADDRESSES_TABLE: u16 = 0x0004;
/// Frame and error counters; read only.
pub const MIB_ID_COUNTERS_TABLE: u16 = 0x100c;
/// Enable a transmit BlockAck session for a TID (open firmware only).
pub const MIB_ID_PRIVATE_TX_BA_SESSION: u16 = 0xff48;

#[derive(Clone, Copy, Immutable, IntoBytes)]
#[repr(C)]
struct HeaderWire {
    len: U16,
    id: U16,
}

#[derive(Clone, Copy, FromBytes, Immutable, IntoBytes, KnownLayout)]
#[repr(C)]
struct ConfigurationRequestWire {
    max_tx_msdu_lifetime: U32,
    max_rx_lifetime: U32,
    rts_threshold: U32,
    dpd_block_len: U16,
    dpd_version: U16,
    station_id: [u8; 6],
    dpd_flags: U16,
}

#[derive(Clone, Copy, Immutable, IntoBytes)]
#[repr(C)]
struct StartupIndicationWire {
    input_buffers: U16,
    input_buffer_size: U16,
    hardware_id: U16,
    hardware_sub_id: U16,
    status: U16,
    firmware_capabilities: U16,
    firmware_type: U16,
    firmware_api: U16,
    firmware_build: U16,
    firmware_version: U16,
    label: [u8; 128],
    config: [U32; 4],
}

#[derive(Clone, Copy, Immutable, IntoBytes)]
#[repr(C)]
struct StatusWire {
    status: U32,
}

#[derive(Clone, Copy, Immutable, IntoBytes)]
#[repr(C)]
struct ReadMibResponseWire {
    status: U32,
    mib_id: U16,
    length: U16,
}

#[derive(Clone, Copy, Immutable, IntoBytes)]
#[repr(C)]
struct JoinResponseWire {
    status: U32,
    min_power_level: U32,
    max_power_level: U32,
}

#[derive(Clone, Copy, Immutable, IntoBytes)]
#[repr(C)]
struct TxConfirmPrefixWire {
    packet_id: U32,
    status: U32,
    tx_rate: u8,
    ack_failures: u8,
    flags: U16,
}

#[derive(Clone, Copy, Immutable, IntoBytes)]
#[repr(C)]
struct Cw1200TxConfirmWire {
    prefix: TxConfirmPrefixWire,
    _delay: [u8; 8],
}

#[derive(Clone, Copy, Immutable, IntoBytes)]
#[repr(C)]
struct Xr819TxConfirmWire {
    prefix: TxConfirmPrefixWire,
    rate_try: [U32; 3],
    _tail: [u8; 8],
}

#[derive(Clone, Copy, Immutable, IntoBytes)]
#[repr(C)]
struct SetPmCompleteWire {
    status: U32,
    psm: U32,
}

/// Shared layout of the 16-byte message header written in front of a received
/// frame. `radio` writes its four little-endian words directly into the DMA
/// headroom so the frame stays zero-copy.
#[derive(Clone, Copy, Immutable, IntoBytes)]
#[repr(C)]
pub(crate) struct ReceiveIndicationHeaderWire {
    len: U16,
    id: U16,
    status: U32,
    channel: U16,
    rate: u8,
    rcpi: u8,
    flags: U32,
}

impl ReceiveIndicationHeaderWire {
    fn new(if_id: u8, len: u16, status: u32, channel: u16, rate: u8, rcpi: u8, flags: u32) -> Self {
        Self {
            len: len.into(),
            id: receive_indication_id(if_id).into(),
            status: status.into(),
            channel: channel.into(),
            rate,
            rcpi,
            flags: flags.into(),
        }
    }

    pub(crate) fn words(self) -> [u32; 4] {
        let bytes = self.as_bytes();
        core::array::from_fn(|index| {
            let word = &bytes[index * 4..index * 4 + 4];
            u32::from_le_bytes([word[0], word[1], word[2], word[3]])
        })
    }
}

pub(crate) fn receive_indication_id(if_id: u8) -> u16 {
    0x0804 | (u16::from(if_id.min(2)) << 6)
}

#[derive(Clone, Copy, Immutable, IntoBytes)]
#[repr(C)]
struct ScanCompleteWire {
    status: U32,
    psm: u8,
    num_channels: u8,
    diagnostics: U16,
}

#[derive(Clone, Copy, Immutable, IntoBytes)]
#[repr(C)]
struct ConfigurationResponseWire {
    status: U32,
    station_id: [u8; 6],
    band: u8,
    _pad: u8,
    capability: U32,
    ranges: [[U32; 3]; 2],
}

#[derive(Clone, Copy, Immutable, IntoBytes)]
#[repr(C)]
struct DebugEventWire {
    event_id: U32,
    data: U32,
}

const _: () = {
    assert!(size_of::<StatusWire>() == 4);
    assert!(size_of::<ReadMibResponseWire>() == 8);
    assert!(size_of::<JoinResponseWire>() == 12);
    assert!(size_of::<Cw1200TxConfirmWire>() == 20);
    assert!(size_of::<Xr819TxConfirmWire>() == 32);
    assert!(size_of::<SetPmCompleteWire>() == 8);
    assert!(size_of::<ReceiveIndicationHeaderWire>() == 16);
    assert!(size_of::<ScanCompleteWire>() == 8);
    assert!(size_of::<ConfigurationResponseWire>() == 40);
    assert!(size_of::<DebugEventWire>() == 8);
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TxConfirmation {
    pub packet_id: u32,
    pub status: u32,
    pub tx_rate: u8,
    pub ack_failures: u8,
    pub flags: u16,
    pub rate_try: [u32; 3],
}

impl TxConfirmation {
    pub const fn simple(packet_id: u32, status: u32, tx_rate: u8, ack_failures: u8) -> Self {
        Self {
            packet_id,
            status,
            tx_rate,
            ack_failures,
            flags: 0,
            rate_try: [0; 3],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Header {
    pub len: u16,
    pub id: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TxPowerRange {
    pub min_power_level: i32,
    pub max_power_level: i32,
    pub stepping: i32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EdcaQueueParameters {
    pub cwmin: u16,
    pub cwmax: u16,
    pub aifns: u8,
    pub txop_limit: u16,
    pub max_rx_lifetime: u32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EdcaParameters {
    pub queues: [EdcaQueueParameters; 4],
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SetBssParameters {
    pub reset_beacon_loss: u8,
    pub beacon_lost_count: u8,
    pub aid: u16,
    pub operational_rate_set: u32,
}

impl SetBssParameters {
    pub fn parse(payload: &[u8]) -> Result<Self, Error> {
        if payload.len() < 8 {
            return Err(Error::InvalidLength);
        }
        Ok(Self {
            reset_beacon_loss: payload[0],
            beacon_lost_count: payload[1],
            aid: u16::from_le_bytes([payload[2], payload[3]]),
            operational_rate_set: u32::from_le_bytes([
                payload[4], payload[5], payload[6], payload[7],
            ]),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TxQueueParameters {
    pub queue_id: u8,
    pub ack_policy: u8,
    pub max_transmit_lifetime: u32,
    pub allowed_medium_time: u16,
}

impl TxQueueParameters {
    pub fn parse(payload: &[u8]) -> Result<Self, Error> {
        if payload.len() < 12 || payload[0] > 3 {
            return Err(Error::InvalidLength);
        }
        Ok(Self {
            queue_id: payload[0],
            ack_policy: payload[2],
            max_transmit_lifetime: u32::from_le_bytes([
                payload[4], payload[5], payload[6], payload[7],
            ]),
            allowed_medium_time: u16::from_le_bytes([payload[8], payload[9]]),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WriteMibRequest<'a> {
    pub mib_id: u16,
    pub data: &'a [u8],
}

impl WriteMibRequest<'_> {
    pub fn parse(payload: &[u8]) -> Result<WriteMibRequest<'_>, Error> {
        if payload.len() < 4 {
            return Err(Error::Truncated);
        }
        let mib_id = u16::from_le_bytes([payload[0], payload[1]]);
        let length = usize::from(u16::from_le_bytes([payload[2], payload[3]]));
        let data = payload.get(4..4 + length).ok_or(Error::InvalidLength)?;
        Ok(WriteMibRequest { mib_id, data })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AddKeyRequest<'a> {
    pub key_type: u8,
    pub index: u8,
    pub data: &'a [u8],
}

impl AddKeyRequest<'_> {
    pub fn parse(payload: &[u8]) -> Result<AddKeyRequest<'_>, Error> {
        if payload.len() < 44 {
            return Err(Error::InvalidLength);
        }
        Ok(AddKeyRequest {
            key_type: payload[0],
            index: payload[1],
            data: &payload[4..44],
        })
    }
}

/// SWITCH_CHANNEL request: mode, switch count and the new channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SwitchChannelRequest {
    pub channel: u16,
}

impl SwitchChannelRequest {
    pub fn parse(payload: &[u8]) -> Result<Self, Error> {
        match payload {
            [_mode, _count, low, high, ..] => Ok(Self {
                channel: u16::from_le_bytes([*low, *high]),
            }),
            _ => Err(Error::InvalidLength),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RemoveKeyRequest {
    pub index: u8,
}

impl RemoveKeyRequest {
    pub fn parse(payload: &[u8]) -> Result<Self, Error> {
        if payload.len() < 4 {
            return Err(Error::InvalidLength);
        }
        Ok(Self { index: payload[0] })
    }
}

impl EdcaParameters {
    pub fn parse(payload: &[u8]) -> Result<Self, Error> {
        if payload.len() < 44 {
            return Err(Error::InvalidLength);
        }
        let read_u16 = |offset: usize| u16::from_le_bytes([payload[offset], payload[offset + 1]]);
        let read_u32 = |offset: usize| {
            u32::from_le_bytes([
                payload[offset],
                payload[offset + 1],
                payload[offset + 2],
                payload[offset + 3],
            ])
        };
        let mut queues = [EdcaQueueParameters::default(); 4];
        for wire_index in 0..4 {
            let queue = 3 - wire_index;
            queues[queue] = EdcaQueueParameters {
                cwmin: read_u16(wire_index * 2),
                cwmax: read_u16(8 + wire_index * 2),
                aifns: payload[16 + wire_index],
                txop_limit: read_u16(20 + wire_index * 2),
                max_rx_lifetime: read_u32(28 + wire_index * 4),
            };
        }
        Ok(Self { queues })
    }
}

impl Header {
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_LEN {
            return Err(Error::Truncated);
        }

        let header = Self {
            len: u16::from_le_bytes([bytes[0], bytes[1]]),
            id: u16::from_le_bytes([bytes[2], bytes[3]]),
        };
        if usize::from(header.len) < HEADER_LEN || usize::from(header.len) > bytes.len() {
            return Err(Error::InvalidLength);
        }
        Ok(header)
    }

    pub fn encode(self, output: &mut [u8]) -> Result<(), Error> {
        if output.len() < HEADER_LEN {
            return Err(Error::Truncated);
        }
        let wire = HeaderWire {
            len: self.len.into(),
            id: self.id.into(),
        };
        output[..HEADER_LEN].copy_from_slice(wire.as_bytes());
        Ok(())
    }

    /// Vendor `wsm_dispatch_cmd` (`0x0000e5a0`) applies `MsgId & 0x0c3f`.
    /// This removes sequence bits 13..15 and the CW1200 link-routing field in
    /// bits 6..9 while retaining the request/confirm/indication class bits.
    pub const fn base_id(self) -> u16 {
        self.id & 0x0c3f
    }

    /// XR819 interprets the low two routing bits as its three-entry VIF index;
    /// value 2 is the P2P-device slot and value 3 is invalid. Upstream CW1200
    /// names the wider bits 6..9 field `link_id`, so do not use this accessor
    /// for per-station link-slot routing.
    pub const fn if_id(self) -> u8 {
        ((self.id >> 6) & 3) as u8
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Truncated,
    InvalidLength,
    InvalidDpdLength,
    InvalidScanRequest,
    InvalidJoinRequest,
    InvalidStartRequest,
    OutputTooSmall,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Truncated => "truncated WSM message",
            Self::InvalidLength => "invalid WSM message length",
            Self::InvalidDpdLength => "invalid WSM DPD block length",
            Self::InvalidScanRequest => "invalid WSM start-scan request",
            Self::InvalidJoinRequest => "invalid WSM join request",
            Self::InvalidStartRequest => "invalid WSM start request",
            Self::OutputTooSmall => "WSM output buffer is too small",
        })
    }
}

/// Layout of the entries of a multi-TX confirm. Upstream cw1200 reads
/// 20-byte entries (media and queue delay after the flags); the XR819 driver
/// dialect reads 32 bytes with three rate-try words there instead.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TxConfirmFormat {
    Cw1200,
    Xr819,
}

impl TxConfirmFormat {
    pub const fn entry_len(self) -> usize {
        match self {
            Self::Cw1200 => 20,
            Self::Xr819 => 32,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConfigurationRequest<'a> {
    pub max_tx_msdu_lifetime: u32,
    pub max_rx_lifetime: u32,
    pub rts_threshold: u32,
    pub dpd_version: u16,
    pub station_id: [u8; 6],
    pub dpd_flags: u16,
    pub dpd_data: &'a [u8],
    /// The host padded the message (upstream `wsm_cmd_send()` adds four
    /// bytes to every command), which identifies the upstream dialect.
    pub padded: bool,
}

impl<'a> ConfigurationRequest<'a> {
    pub fn parse(payload: &'a [u8]) -> Result<Self, Error> {
        let (wire, _) =
            ConfigurationRequestWire::ref_from_prefix(payload).map_err(|_| Error::Truncated)?;
        let dpd_block_len = usize::from(wire.dpd_block_len.get());
        if dpd_block_len < 12 || 12 + dpd_block_len > payload.len() {
            return Err(Error::InvalidDpdLength);
        }

        Ok(Self {
            max_tx_msdu_lifetime: wire.max_tx_msdu_lifetime.get(),
            max_rx_lifetime: wire.max_rx_lifetime.get(),
            rts_threshold: wire.rts_threshold.get(),
            dpd_version: wire.dpd_version.get(),
            station_id: wire.station_id,
            dpd_flags: wire.dpd_flags.get(),
            dpd_data: &payload[size_of::<ConfigurationRequestWire>()..12 + dpd_block_len],
            padded: payload.len() >= 12 + dpd_block_len + 4,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScanChannel {
    pub number: u16,
    pub min_channel_time: u32,
    pub max_channel_time: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StartScanRequest<'a> {
    pub band: u8,
    pub scan_type: u8,
    pub flags: u8,
    pub max_tx_rate: u8,
    pub auto_scan_interval: u32,
    pub num_probes: u8,
    pub num_channels: u8,
    pub num_ssids: u8,
    pub probe_delay: u8,
    channel_bytes: &'a [u8],
    ssid_bytes: &'a [u8],
}

impl<'a> StartScanRequest<'a> {
    const FIXED_LEN: usize = 12;
    const CHANNEL_LEN: usize = 16;
    const SSID_LEN: usize = 36;
    const MAX_CHANNELS: usize = 48;
    const MAX_SSIDS: usize = 2;

    pub fn parse(payload: &'a [u8]) -> Result<Self, Error> {
        if payload.len() < Self::FIXED_LEN {
            return Err(Error::Truncated);
        }

        let num_channels = usize::from(payload[9]);
        let num_ssids = usize::from(payload[10]);
        if num_channels > Self::MAX_CHANNELS || num_ssids > Self::MAX_SSIDS {
            return Err(Error::InvalidScanRequest);
        }

        let channels_len = num_channels
            .checked_mul(Self::CHANNEL_LEN)
            .ok_or(Error::InvalidScanRequest)?;
        let ssids_len = num_ssids
            .checked_mul(Self::SSID_LEN)
            .ok_or(Error::InvalidScanRequest)?;
        let ssids_offset = Self::FIXED_LEN
            .checked_add(channels_len)
            .ok_or(Error::InvalidScanRequest)?;
        let end = ssids_offset
            .checked_add(ssids_len)
            .ok_or(Error::InvalidScanRequest)?;
        if end > payload.len() {
            return Err(Error::InvalidScanRequest);
        }

        let request = Self {
            band: payload[0],
            scan_type: payload[1],
            flags: payload[2],
            max_tx_rate: payload[3],
            auto_scan_interval: read_u32(payload, 4)?,
            num_probes: payload[8],
            num_channels: payload[9],
            num_ssids: payload[10],
            probe_delay: payload[11],
            channel_bytes: &payload[Self::FIXED_LEN..ssids_offset],
            ssid_bytes: &payload[ssids_offset..end],
        };

        for index in 0..num_ssids {
            request.ssid(index)?;
        }
        Ok(request)
    }

    pub fn channel(&self, index: usize) -> Result<ScanChannel, Error> {
        if index >= usize::from(self.num_channels) {
            return Err(Error::InvalidScanRequest);
        }
        let offset = index * Self::CHANNEL_LEN;
        Ok(ScanChannel {
            number: read_u16(self.channel_bytes, offset)?,
            min_channel_time: read_u32(self.channel_bytes, offset + 4)?,
            max_channel_time: read_u32(self.channel_bytes, offset + 8)?,
        })
    }

    pub fn ssid(&self, index: usize) -> Result<&'a [u8], Error> {
        if index >= usize::from(self.num_ssids) {
            return Err(Error::InvalidScanRequest);
        }
        let offset = index * Self::SSID_LEN;
        let length = usize::try_from(read_u32(self.ssid_bytes, offset)?)
            .map_err(|_| Error::InvalidScanRequest)?;
        if length > 32 {
            return Err(Error::InvalidScanRequest);
        }
        Ok(&self.ssid_bytes[offset + 4..offset + 4 + length])
    }
}

/// UPDATE_IE (0x001b): elements that replace their namesakes in the
/// beacon (`what` bit 0), probe-response (bit 1) or probe-request (bit 2)
/// template.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UpdateIeRequest<'a> {
    pub what: u16,
    /// How many elements follow.
    pub count: u16,
    pub elements: &'a [u8],
}

impl<'a> UpdateIeRequest<'a> {
    pub fn parse(payload: &'a [u8]) -> Result<Self, Error> {
        Ok(Self {
            what: read_u16(payload, 0)?,
            count: read_u16(payload, 2)?,
            elements: payload.get(4..).ok_or(Error::Truncated)?,
        })
    }
}

/// What START asks the interface to become.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartMode {
    /// Mode 0: an access point.
    AccessPoint,
    /// Mode 2, the host's listen mode: receive on a channel without joining
    /// or beaconing.
    Listen,
}

/// START (0x0017): become an access point, or listen. The host sends it
/// before the beacon template; BEACON_TRANSMIT turns beaconing on. P2P
/// group owners (mode 1) and bands other than 2.4 GHz do not parse.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StartRequest<'a> {
    pub mode: StartMode,
    pub channel_number: u16,
    /// Time units (1024 us).
    pub beacon_interval: u32,
    pub dtim_period: u8,
    pub preamble_type: u8,
    /// Empty for a hidden SSID.
    pub ssid: &'a [u8],
    pub basic_rate_set: u32,
}

impl<'a> StartRequest<'a> {
    pub const PAYLOAD_LEN: usize = 52;

    pub fn parse(payload: &'a [u8]) -> Result<Self, Error> {
        if payload.len() < Self::PAYLOAD_LEN {
            return Err(Error::InvalidStartRequest);
        }
        let ssid_len = usize::from(payload[15]);
        if ssid_len > 32 {
            return Err(Error::InvalidStartRequest);
        }
        let mode = match payload[0] {
            0 => StartMode::AccessPoint,
            2 => StartMode::Listen,
            _ => return Err(Error::InvalidStartRequest),
        };
        if payload[1] != 0 {
            return Err(Error::InvalidStartRequest);
        }
        Ok(Self {
            mode,
            channel_number: read_u16(payload, 2)?,
            beacon_interval: read_u32(payload, 8)?,
            dtim_period: payload[12],
            preamble_type: payload[13],
            ssid: &payload[16..16 + ssid_len],
            basic_rate_set: read_u32(payload, 48)?,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JoinRequest<'a> {
    pub mode: u8,
    pub band: u8,
    pub channel_number: u16,
    pub bssid: [u8; 6],
    pub atim_window: u16,
    pub preamble_type: u8,
    pub probe_for_join: bool,
    pub dtim_period: u8,
    pub flags: u8,
    pub ssid: &'a [u8],
    pub beacon_interval: u32,
    pub basic_rate_set: u32,
}

impl<'a> JoinRequest<'a> {
    pub const PAYLOAD_LEN: usize = 60;

    pub fn parse(payload: &'a [u8]) -> Result<Self, Error> {
        if payload.len() < Self::PAYLOAD_LEN {
            return Err(Error::InvalidJoinRequest);
        }
        let ssid_len =
            usize::try_from(read_u32(payload, 0x10)?).map_err(|_| Error::InvalidJoinRequest)?;
        if ssid_len > 32 {
            return Err(Error::InvalidJoinRequest);
        }
        let mut bssid = [0_u8; 6];
        bssid.copy_from_slice(&payload[4..10]);
        Ok(Self {
            mode: payload[0],
            band: payload[1],
            channel_number: read_u16(payload, 2)?,
            bssid,
            atim_window: read_u16(payload, 0x0a)?,
            preamble_type: payload[0x0c],
            probe_for_join: payload[0x0d] != 0,
            dtim_period: payload[0x0e],
            flags: payload[0x0f],
            ssid: &payload[0x14..0x14 + ssid_len],
            beacon_interval: read_u32(payload, 0x34)?,
            basic_rate_set: read_u32(payload, 0x38)?,
        })
    }

    pub const fn supported_sta_shape(&self) -> bool {
        self.mode == 1
            && self.band == 0
            && self.channel_number >= 1
            && self.channel_number <= 14
            && self.atim_window == 0
            && self.preamble_type == 0
            && self.flags & 0x1b == 0
    }

    /// Flag 0x20: the host waits for a join-complete indication.
    pub const fn wants_complete_indication(&self) -> bool {
        self.flags & 0x20 != 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TxRequest<'a> {
    pub packet_id: u32,
    pub max_tx_rate: u8,
    pub queue_id: u8,
    pub more: bool,
    pub flags: u8,
    pub expire_time: u32,
    pub ht_tx_parameters: u32,
    pub frame: &'a [u8],
}

impl<'a> TxRequest<'a> {
    pub const PAYLOAD_HEADER_LEN: usize = 20;

    pub fn parse(payload: &'a [u8]) -> Result<Self, Error> {
        if payload.len() < Self::PAYLOAD_HEADER_LEN {
            return Err(Error::Truncated);
        }
        let shifted = payload[7] & 0x80 != 0;
        let frame_offset = Self::PAYLOAD_HEADER_LEN + if shifted { 2 } else { 0 };
        let frame = payload.get(frame_offset..).ok_or(Error::Truncated)?;
        if frame.len() < 2 {
            return Err(Error::Truncated);
        }
        let frame_control = u16::from_le_bytes([frame[0], frame[1]]);
        // A compressed BlockAckReq is a 20-octet control frame; every other frame
        // this path carries has at least the 24-octet data header.
        let minimum = if frame_control & 0x00fc == 0x0084 {
            20
        } else {
            24
        };
        if frame.len() < minimum {
            return Err(Error::Truncated);
        }
        Ok(Self {
            packet_id: read_u32(payload, 0)?,
            max_tx_rate: payload[4],
            queue_id: payload[5],
            more: payload[6] != 0,
            flags: payload[7],
            expire_time: read_u32(payload, 12)?,
            ht_tx_parameters: read_u32(payload, 16)?,
            frame,
        })
    }

    pub fn is_unicast(&self) -> bool {
        self.frame[4] & 1 == 0
    }

    pub fn is_unicast_management(&self) -> bool {
        let frame_control = u16::from_le_bytes([self.frame[0], self.frame[1]]);
        frame_control & 0x000c == 0 && self.frame[4] & 1 == 0
    }

    pub fn is_unicast_eapol(&self) -> bool {
        const EAPOL_SNAP: [u8; 8] = [0xaa, 0xaa, 0x03, 0x00, 0x00, 0x00, 0x88, 0x8e];
        let frame_control = u16::from_le_bytes([self.frame[0], self.frame[1]]);
        if frame_control & 0x000c != 0x0008 || self.frame[4] & 1 != 0 {
            return false;
        }
        let mut llc = if frame_control & 0x0300 == 0x0300 {
            30
        } else {
            24
        };
        if frame_control & 0x008c == 0x0088 {
            llc += if frame_control & 0x8000 != 0 { 6 } else { 2 };
        }
        if frame_control & 0x4000 != 0 {
            llc += 8;
        }
        self.frame.get(llc..llc + EAPOL_SNAP.len()) == Some(EAPOL_SNAP.as_slice())
    }

    /// Ordinary data goes through the host TX path (aggregates, batches);
    /// EAPOL, management, control and null frames through the single
    /// management publication.
    pub fn takes_data_path(&self) -> bool {
        (self.is_unicast_data() && !self.is_unicast_eapol()) || self.is_group_data()
    }

    pub fn is_unicast_data(&self) -> bool {
        let frame_control = u16::from_le_bytes([self.frame[0], self.frame[1]]);
        frame_control & 0x000c == 0x0008 && frame_control & 0x0040 == 0 && self.frame[4] & 1 == 0
    }

    /// A group-addressed data frame with a body: what an access point sends
    /// its whole BSS.
    pub fn is_group_data(&self) -> bool {
        let frame_control = u16::from_le_bytes([self.frame[0], self.frame[1]]);
        frame_control & 0x000c == 0x0008 && frame_control & 0x0040 == 0 && self.frame[4] & 1 != 0
    }

    /// A unicast null-data frame (QoS or not): mac80211's probe whether a
    /// peer is still there, and a station's power save notice.
    pub fn is_unicast_null_data(&self) -> bool {
        let frame_control = u16::from_le_bytes([self.frame[0], self.frame[1]]);
        frame_control & 0x007c == 0x0048 && self.frame[4] & 1 == 0
    }

    /// A unicast compressed BlockAckReq. mac80211 builds one whenever it has to
    /// abandon an aggregate member, and it is the only control frame this
    /// firmware transmits.
    pub fn is_unicast_control(&self) -> bool {
        self.frame.len() >= 20
            && u16::from_le_bytes([self.frame[0], self.frame[1]]) & 0x00fc == 0x0084
            && self.frame[4] & 1 == 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResetRequest {
    /// The upstream driver sends zero to reset statistics and one to retain
    /// them. Link ID is encoded in the WSM header rather than this payload.
    pub reset_statistics: bool,
}

impl ResetRequest {
    pub fn parse(payload: &[u8]) -> Result<Self, Error> {
        Ok(Self {
            reset_statistics: read_u32(payload, 0)? == 0,
        })
    }
}

/// A host command, decoded from its id. The body is a `Result`: a malformed
/// body still needs the confirmation shaped for its command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Request<'a> {
    Configuration(Result<ConfigurationRequest<'a>, Error>),
    Reset(Result<ResetRequest, Error>),
    ReadMib(Option<u16>),
    WriteMib(Result<WriteMibRequest<'a>, Error>),
    StartScan(Result<StartScanRequest<'a>, Error>),
    StopScan,
    Tx(Result<TxRequest<'a>, Error>),
    Join(Result<JoinRequest<'a>, Error>),
    AddKey(Result<AddKeyRequest<'a>, Error>),
    RemoveKey(Result<RemoveKeyRequest, Error>),
    /// SET_PM: the mode and the fast PS idle period (500 us units).
    SetPm(Result<(u8, u8), Error>),
    SetBssParams(Result<SetBssParameters, Error>),
    TxQueueParams(Result<TxQueueParameters, Error>),
    EdcaParams(Result<EdcaParameters, Error>),
    SwitchChannel(Result<SwitchChannelRequest, Error>),
    UpdateIe(Result<UpdateIeRequest<'a>, Error>),
    Start(Result<StartRequest<'a>, Error>),
    /// BEACON_TRANSMIT (0x0018): beaconing on or off.
    BeaconTransmit(Result<bool, Error>),
    /// MAP_LINK (0x001c): the header's link ID now names this station.
    MapLink(Result<[u8; 6], Error>),
    /// A command the firmware does not implement.
    Unsupported(u16),
}

impl<'a> Request<'a> {
    pub fn parse(id: u16, payload: &'a [u8]) -> Self {
        match id {
            CONFIGURATION_REQ_ID => Self::Configuration(ConfigurationRequest::parse(payload)),
            RESET_REQ_ID => Self::Reset(ResetRequest::parse(payload)),
            READ_MIB_REQ_ID => Self::ReadMib(read_u16(payload, 0).ok()),
            WRITE_MIB_REQ_ID => Self::WriteMib(WriteMibRequest::parse(payload)),
            START_SCAN_REQ_ID => Self::StartScan(StartScanRequest::parse(payload)),
            STOP_SCAN_REQ_ID => Self::StopScan,
            TX_REQ_ID => Self::Tx(TxRequest::parse(payload)),
            JOIN_REQ_ID => Self::Join(JoinRequest::parse(payload)),
            ADD_KEY_REQ_ID => Self::AddKey(AddKeyRequest::parse(payload)),
            REMOVE_KEY_REQ_ID => Self::RemoveKey(RemoveKeyRequest::parse(payload)),
            SET_PM_REQ_ID => Self::SetPm(match payload {
                [mode, idle, ..] => Ok((*mode, *idle)),
                _ => Err(Error::InvalidLength),
            }),
            SET_BSS_PARAMS_REQ_ID => Self::SetBssParams(SetBssParameters::parse(payload)),
            TX_QUEUE_PARAMS_REQ_ID => Self::TxQueueParams(TxQueueParameters::parse(payload)),
            EDCA_PARAMS_REQ_ID => Self::EdcaParams(EdcaParameters::parse(payload)),
            SWITCH_CHANNEL_REQ_ID => Self::SwitchChannel(SwitchChannelRequest::parse(payload)),
            UPDATE_IE_REQ_ID => Self::UpdateIe(UpdateIeRequest::parse(payload)),
            START_REQ_ID => Self::Start(StartRequest::parse(payload)),
            BEACON_TRANSMIT_REQ_ID => {
                Self::BeaconTransmit(read_u32(payload, 0).map(|enable| enable != 0))
            }
            MAP_LINK_REQ_ID => Self::MapLink(
                payload
                    .get(..6)
                    .and_then(|mac| mac.try_into().ok())
                    .ok_or(Error::Truncated),
            ),
            _ => Self::Unsupported(id),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StartupIndication<'a> {
    pub input_buffers: u16,
    pub input_buffer_size: u16,
    pub status: u16,
    pub hardware_id: u16,
    pub hardware_sub_id: u16,
    pub firmware_capabilities: u16,
    pub firmware_type: u16,
    pub firmware_api: u16,
    pub firmware_build: u16,
    pub firmware_version: u16,
    pub label: &'a [u8],
    pub config: [u32; 4],
}

impl StartupIndication<'_> {
    pub const PAYLOAD_LEN: usize = 164;

    pub fn encode(self, output: &mut [u8]) -> Result<usize, Error> {
        let total_len = HEADER_LEN + Self::PAYLOAD_LEN;
        if output.len() < total_len {
            return Err(Error::OutputTooSmall);
        }

        Header {
            len: total_len as u16,
            id: STARTUP_IND_ID,
        }
        .encode(output)?;

        let mut label = [0; 128];
        let label_len = self.label.len().min(127);
        label[..label_len].copy_from_slice(&self.label[..label_len]);
        let wire = StartupIndicationWire {
            input_buffers: self.input_buffers.into(),
            input_buffer_size: self.input_buffer_size.into(),
            hardware_id: self.hardware_id.into(),
            hardware_sub_id: self.hardware_sub_id.into(),
            status: self.status.into(),
            firmware_capabilities: self.firmware_capabilities.into(),
            firmware_type: self.firmware_type.into(),
            firmware_api: self.firmware_api.into(),
            firmware_build: self.firmware_build.into(),
            firmware_version: self.firmware_version.into(),
            label,
            config: self.config.map(Into::into),
        };
        output[HEADER_LEN..total_len].copy_from_slice(wire.as_bytes());
        Ok(total_len)
    }
}

fn write_wire(
    output: &mut [u8],
    offset: usize,
    wire: &(impl IntoBytes + Immutable),
) -> Result<(), Error> {
    let bytes = wire.as_bytes();
    let end = offset
        .checked_add(bytes.len())
        .ok_or(Error::OutputTooSmall)?;
    output
        .get_mut(offset..end)
        .ok_or(Error::OutputTooSmall)?
        .copy_from_slice(bytes);
    Ok(())
}

fn tx_confirm_prefix(confirmation: TxConfirmation) -> TxConfirmPrefixWire {
    TxConfirmPrefixWire {
        packet_id: confirmation.packet_id.into(),
        status: confirmation.status.into(),
        tx_rate: confirmation.tx_rate,
        ack_failures: confirmation.ack_failures,
        flags: confirmation.flags.into(),
    }
}

pub fn encode_status_response(id: u16, status: u32, output: &mut [u8]) -> Result<usize, Error> {
    const LEN: usize = HEADER_LEN + 4;
    if output.len() < LEN {
        return Err(Error::OutputTooSmall);
    }
    Header {
        len: LEN as u16,
        id,
    }
    .encode(output)?;
    write_wire(
        output,
        HEADER_LEN,
        &StatusWire {
            status: status.into(),
        },
    )?;
    Ok(LEN)
}

/// Confirmation layout consumed by mainline `wsm_read_mib_confirm`: status,
/// echoed MIB ID, returned byte count, then data. Unsupported reads use a zero
/// byte count but retain the complete fixed prefix to avoid parser underflow.
pub fn encode_read_mib_data_response(
    status: u32,
    mib_id: u16,
    data: &[u8],
    output: &mut [u8],
) -> Result<usize, Error> {
    let Some(len) = (HEADER_LEN + 8).checked_add(data.len()) else {
        return Err(Error::OutputTooSmall);
    };
    if len > u16::MAX as usize || output.len() < len {
        return Err(Error::OutputTooSmall);
    }
    Header {
        len: len as u16,
        id: READ_MIB_RESP_ID,
    }
    .encode(output)?;
    write_wire(
        output,
        HEADER_LEN,
        &ReadMibResponseWire {
            status: status.into(),
            mib_id: mib_id.into(),
            length: (data.len() as u16).into(),
        },
    )?;
    output[HEADER_LEN + 8..len].copy_from_slice(data);
    Ok(len)
}

pub fn encode_read_mib_response(
    status: u32,
    mib_id: u16,
    output: &mut [u8],
) -> Result<usize, Error> {
    encode_read_mib_data_response(status, mib_id, &[], output)
}

/// Twelve-byte payload required by mainline `wsm_join_confirm`, even when the
/// operation is rejected before real association support is available.
pub fn encode_join_response(
    status: u32,
    min_power_level: i32,
    max_power_level: i32,
    output: &mut [u8],
) -> Result<usize, Error> {
    const LEN: usize = HEADER_LEN + 12;
    if output.len() < LEN {
        return Err(Error::OutputTooSmall);
    }
    Header {
        len: LEN as u16,
        id: JOIN_RESP_ID,
    }
    .encode(output)?;
    write_wire(
        output,
        HEADER_LEN,
        &JoinResponseWire {
            status: status.into(),
            min_power_level: (min_power_level as u32).into(),
            max_power_level: (max_power_level as u32).into(),
        },
    )?;
    Ok(LEN)
}

/// One `TX_CONFIRM`: the header, then the fields of one multi-TX confirm
/// entry in `format`, so single and batched confirmations always match.
pub fn encode_tx_confirm(
    format: TxConfirmFormat,
    confirmation: TxConfirmation,
    output: &mut [u8],
) -> Result<usize, Error> {
    let total_len = HEADER_LEN + format.entry_len();
    if output.len() < total_len {
        return Err(Error::OutputTooSmall);
    }
    Header {
        len: total_len as u16,
        id: TX_CONFIRM_ID,
    }
    .encode(output)?;
    encode_tx_confirm_entry(format, confirmation, HEADER_LEN, output)?;
    Ok(total_len)
}

pub fn encode_multi_tx_confirm_header(
    format: TxConfirmFormat,
    count: usize,
    output: &mut [u8],
) -> Result<usize, Error> {
    if count == 0 {
        return Err(Error::InvalidLength);
    }
    let total_len = HEADER_LEN + 4 + count * format.entry_len();
    if output.len() < total_len || total_len > u16::MAX as usize {
        return Err(Error::OutputTooSmall);
    }
    Header {
        len: total_len as u16,
        id: MULTI_TX_CONFIRM_ID,
    }
    .encode(output)?;
    let count = U32::from(count as u32);
    write_wire(output, HEADER_LEN, &count)?;
    Ok(total_len)
}

/// One multi-TX confirm entry at `offset`. The cw1200 format leaves the
/// media and queue delays zero and drops the rate-try words.
pub fn encode_tx_confirm_entry(
    format: TxConfirmFormat,
    confirmation: TxConfirmation,
    offset: usize,
    output: &mut [u8],
) -> Result<(), Error> {
    let prefix = tx_confirm_prefix(confirmation);
    match format {
        TxConfirmFormat::Cw1200 => write_wire(
            output,
            offset,
            &Cw1200TxConfirmWire {
                prefix,
                _delay: [0; 8],
            },
        ),
        TxConfirmFormat::Xr819 => write_wire(
            output,
            offset,
            &Xr819TxConfirmWire {
                prefix,
                rate_try: confirmation.rate_try.map(Into::into),
                _tail: [0; 8],
            },
        ),
    }
}

pub fn encode_join_complete_indication(status: u32, output: &mut [u8]) -> Result<usize, Error> {
    encode_status_indication(JOIN_COMPLETE_IND_ID, status, output)
}

/// The channel switch a SWITCH_CHANNEL request started has finished.
pub fn encode_switch_channel_indication(status: u32, output: &mut [u8]) -> Result<usize, Error> {
    encode_status_indication(SWITCH_CHANNEL_IND_ID, status, output)
}

/// A SET_PM request took effect; `psm` is the power mode now in force.
pub fn encode_set_pm_complete_indication(psm: u8, output: &mut [u8]) -> Result<usize, Error> {
    const LEN: usize = HEADER_LEN + 8;
    if output.len() < LEN {
        return Err(Error::OutputTooSmall);
    }
    Header {
        len: LEN as u16,
        id: SET_PM_COMPLETE_IND_ID,
    }
    .encode(output)?;
    write_wire(
        output,
        HEADER_LEN,
        &SetPmCompleteWire {
            status: 0.into(),
            psm: u32::from(psm).into(),
        },
    )?;
    Ok(LEN)
}

/// SUSPEND_RESUME (0x080c), multicast start: the DTIM beacon announcing
/// buffered group frames is out, and stations in power save are awake to
/// receive them (cw1200 `wsm_suspend_resume_indication`: bit 0 start,
/// bit 3 multicast).
pub fn encode_multicast_start_indication(output: &mut [u8]) -> Result<usize, Error> {
    encode_status_indication(SUSPEND_RESUME_IND_ID, 0x9, output)
}

fn encode_status_indication(id: u16, status: u32, output: &mut [u8]) -> Result<usize, Error> {
    const LEN: usize = HEADER_LEN + 4;
    if output.len() < LEN {
        return Err(Error::OutputTooSmall);
    }
    Header {
        len: LEN as u16,
        id,
    }
    .encode(output)?;
    write_wire(
        output,
        HEADER_LEN,
        &StatusWire {
            status: status.into(),
        },
    )?;
    Ok(LEN)
}

pub(crate) fn receive_indication_header_words(
    if_id: u8,
    len: u16,
    channel: u16,
    rate: u8,
    rcpi: u8,
    flags: u32,
) -> [u32; 4] {
    ReceiveIndicationHeaderWire::new(if_id, len, 0, channel, rate, rcpi, flags).words()
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn encode_receive_indication(
    if_id: u8,
    status: u32,
    channel: u16,
    rate: u8,
    rcpi: u8,
    flags: u32,
    frame: &[u8],
    output: &mut [u8],
) -> Result<usize, Error> {
    const METADATA_LEN: usize = 12;
    let len = HEADER_LEN + METADATA_LEN + frame.len();
    if if_id > 2 || len > u16::MAX as usize || output.len() < len {
        return Err(Error::OutputTooSmall);
    }
    let header =
        ReceiveIndicationHeaderWire::new(if_id, len as u16, status, channel, rate, rcpi, flags);
    write_wire(output, 0, &header)?;
    output[HEADER_LEN + METADATA_LEN..len].copy_from_slice(frame);
    Ok(len)
}

pub fn encode_scan_complete_indication(
    status: u32,
    psm: u8,
    num_channels: u8,
    diagnostics: u16,
    output: &mut [u8],
) -> Result<usize, Error> {
    const LEN: usize = HEADER_LEN + 8;
    if output.len() < LEN {
        return Err(Error::OutputTooSmall);
    }
    Header {
        len: LEN as u16,
        id: SCAN_COMPLETE_IND_ID,
    }
    .encode(output)?;
    write_wire(
        output,
        HEADER_LEN,
        &ScanCompleteWire {
            status: status.into(),
            psm,
            num_channels,
            diagnostics: diagnostics.into(),
        },
    )?;
    Ok(LEN)
}

pub fn encode_configuration_response(
    station_id: [u8; 6],
    tx_power_ranges: [TxPowerRange; 2],
    output: &mut [u8],
) -> Result<usize, Error> {
    const LEN: usize = HEADER_LEN + 40;
    if output.len() < LEN {
        return Err(Error::OutputTooSmall);
    }
    Header {
        len: LEN as u16,
        id: 0x0409,
    }
    .encode(output)?;
    write_wire(
        output,
        HEADER_LEN,
        &ConfigurationResponseWire {
            status: 0.into(),
            station_id,
            band: 1,
            _pad: 0,
            capability: 0x0000_3fff.into(),
            ranges: tx_power_ranges.map(|range| {
                [
                    (range.min_power_level as u32).into(),
                    (range.max_power_level as u32).into(),
                    (range.stepping as u32).into(),
                ]
            }),
        },
    )?;
    Ok(LEN)
}

/// XR819 open-firmware debug event indication.
pub fn encode_debug_event(event_id: u32, data: u32, output: &mut [u8]) -> Option<usize> {
    const LEN: usize = HEADER_LEN + 8;
    if output.len() < LEN {
        return None;
    }
    Header {
        len: LEN as u16,
        id: 0x0805,
    }
    .encode(output)
    .ok()?;
    write_wire(
        output,
        HEADER_LEN,
        &DebugEventWire {
            event_id: event_id.into(),
            data: data.into(),
        },
    )
    .ok()?;
    Some(LEN)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, Error> {
    let value = bytes.get(offset..offset + 2).ok_or(Error::Truncated)?;
    Ok(u16::from_le_bytes([value[0], value[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, Error> {
    let value = bytes.get(offset..offset + 4).ok_or(Error::Truncated)?;
    Ok(u32::from_le_bytes([value[0], value[1], value[2], value[3]]))
}

#[cfg(test)]
fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_and_beacon_transmit_parse_the_upstream_layout() {
        // wsm_start(): mode, band, channel, CT window, beacon interval, DTIM,
        // preamble, probe delay, SSID length, SSID[32], basic rates.
        let mut payload = [0_u8; 52];
        payload[2..4].copy_from_slice(&6_u16.to_le_bytes());
        payload[8..12].copy_from_slice(&100_u32.to_le_bytes());
        payload[12] = 2;
        payload[14] = 100;
        payload[15] = 4;
        payload[16..20].copy_from_slice(b"xr81");
        payload[48..52].copy_from_slice(&0x15_u32.to_le_bytes());
        let Request::Start(Ok(start)) = Request::parse(START_REQ_ID, &payload) else {
            panic!("START did not parse");
        };
        assert_eq!(
            (
                start.mode,
                start.channel_number,
                start.beacon_interval,
                start.dtim_period,
                start.ssid,
                start.basic_rate_set
            ),
            (StartMode::AccessPoint, 6, 100, 2, &b"xr81"[..], 0x15)
        );
        // P2P group owner, or the 5 GHz band.
        for offset in [0, 1] {
            let mut payload = payload;
            payload[offset] = 1;
            assert!(matches!(
                Request::parse(START_REQ_ID, &payload),
                Request::Start(Err(_))
            ));
        }
        payload[15] = 33;
        assert!(matches!(
            Request::parse(START_REQ_ID, &payload),
            Request::Start(Err(_))
        ));
        assert_eq!(
            Request::parse(BEACON_TRANSMIT_REQ_ID, &1_u32.to_le_bytes()),
            Request::BeaconTransmit(Ok(true))
        );
        assert_eq!(
            Request::parse(MAP_LINK_REQ_ID, &[1, 2, 3, 4, 5, 6, 0, 0]),
            Request::MapLink(Ok([1, 2, 3, 4, 5, 6]))
        );
    }

    #[test]
    fn requests_decode_by_id_and_keep_malformed_bodies() {
        assert_eq!(Request::parse(STOP_SCAN_REQ_ID, &[]), Request::StopScan);
        assert_eq!(
            Request::parse(READ_MIB_REQ_ID, &[0x0c, 0x10, 0, 0]),
            Request::ReadMib(Some(0x100c))
        );
        assert_eq!(
            Request::parse(READ_MIB_REQ_ID, &[0x0c]),
            Request::ReadMib(None)
        );
        assert!(matches!(
            Request::parse(JOIN_REQ_ID, &[0; 8]),
            Request::Join(Err(_))
        ));
        assert!(matches!(
            Request::parse(TX_REQ_ID, &[]),
            Request::Tx(Err(_))
        ));
        assert_eq!(Request::parse(0x0003, &[]), Request::Unsupported(0x0003));
    }

    #[test]
    fn header_masks_transport_fields() {
        let header = Header { len: 8, id: 0xa449 };
        assert_eq!(header.base_id(), CONFIGURATION_RESP_ID);
        assert_eq!(header.if_id(), 1);
    }

    #[test]
    fn startup_indication_matches_cw1200_layout() {
        let mut output = [0xaa; 168];
        let len = StartupIndication {
            input_buffers: 30,
            input_buffer_size: 1632,
            status: 0,
            hardware_id: 7,
            hardware_sub_id: 9,
            firmware_capabilities: 1,
            firmware_type: 2,
            firmware_api: 1060,
            firmware_build: 5258,
            firmware_version: 8,
            label: b"XR819 open firmware",
            config: [1, 2, 3, 4],
        }
        .encode(&mut output)
        .unwrap();

        assert_eq!(len, 168);
        assert_eq!(Header::parse(&output).unwrap().base_id(), STARTUP_IND_ID);
        assert_eq!(&output[4..8], &[30, 0, 0x60, 0x06]);
        assert_eq!(&output[8..14], &[7, 0, 9, 0, 0, 0]);
        assert_eq!(&output[24..43], b"XR819 open firmware");
        assert_eq!(
            &output[152..168],
            &[1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0]
        );
    }

    #[test]
    fn start_scan_request_borrows_channel_and_ssid_records() {
        let mut payload = [0; 12 + 2 * 16 + 36];
        payload[..4].copy_from_slice(&[0, 1, 2, 6]);
        write_u32(&mut payload, 4, 30_000);
        payload[8..12].copy_from_slice(&[3, 2, 1, 5]);
        write_u16(&mut payload, 12, 1);
        write_u32(&mut payload, 16, 10);
        write_u32(&mut payload, 20, 40);
        write_u16(&mut payload, 28, 11);
        write_u32(&mut payload, 32, 20);
        write_u32(&mut payload, 36, 50);
        write_u32(&mut payload, 44, 4);
        payload[48..52].copy_from_slice(b"test");

        let request = StartScanRequest::parse(&payload).unwrap();
        assert_eq!(request.num_channels, 2);
        assert_eq!(request.channel(0).unwrap().number, 1);
        assert_eq!(request.channel(1).unwrap().number, 11);
        assert_eq!(request.channel(1).unwrap().max_channel_time, 50);
        assert_eq!(request.ssid(0).unwrap(), b"test");
    }

    #[test]
    fn set_bss_parameters_match_cw1200_layout() {
        let parameters =
            SetBssParameters::parse(&[1, 20, 0x34, 0x12, 0x78, 0x56, 0x34, 0x12]).unwrap();

        assert_eq!(parameters.reset_beacon_loss, 1);
        assert_eq!(parameters.beacon_lost_count, 20);
        assert_eq!(parameters.aid, 0x1234);
        assert_eq!(parameters.operational_rate_set, 0x1234_5678);
        assert_eq!(SetBssParameters::parse(&[0; 7]), Err(Error::InvalidLength));
    }

    #[test]
    fn requests_ignore_upstream_command_padding() {
        let padded = |payload: &[u8]| [payload, &[0; 4]].concat();
        assert!(SetBssParameters::parse(&padded(&[0; 8])).is_ok());
        assert!(TxQueueParameters::parse(&padded(&[0; 12])).is_ok());
        assert!(EdcaParameters::parse(&padded(&[0; 44])).is_ok());
        assert!(RemoveKeyRequest::parse(&padded(&[0; 4])).is_ok());
        assert_eq!(
            AddKeyRequest::parse(&padded(&[0; 44])).unwrap().data.len(),
            40
        );
        let mib = padded(&[0x03, 0x10, 4, 0, 1, 2, 3, 4]);
        assert_eq!(WriteMibRequest::parse(&mib).unwrap().data, [1, 2, 3, 4]);
        assert!(JoinRequest::parse(&padded(&[0; JoinRequest::PAYLOAD_LEN])).is_ok());
        assert!(StartScanRequest::parse(&padded(&[0; 12])).is_ok());
        assert_eq!(
            SwitchChannelRequest::parse(&padded(&[0, 0, 6, 0])),
            Ok(SwitchChannelRequest { channel: 6 })
        );
    }

    #[test]
    fn edca_request_restores_linux_queue_order() {
        let mut payload = [0_u8; 44];
        for wire_index in 0..4 {
            write_u16(&mut payload, wire_index * 2, 10 + wire_index as u16);
            write_u16(&mut payload, 8 + wire_index * 2, 20 + wire_index as u16);
            payload[16 + wire_index] = 30 + wire_index as u8;
            write_u16(&mut payload, 20 + wire_index * 2, 40 + wire_index as u16);
            write_u32(&mut payload, 28 + wire_index * 4, 50 + wire_index as u32);
        }
        let parameters = EdcaParameters::parse(&payload).unwrap();
        assert_eq!(parameters.queues[3].cwmin, 10);
        assert_eq!(parameters.queues[0].cwmin, 13);
        assert_eq!(parameters.queues[2].max_rx_lifetime, 51);
        assert_eq!(parameters.queues[1].txop_limit, 42);
    }

    #[test]
    fn receive_indication_matches_driver_layout() {
        let frame = [0x80, 0x00, 1, 2, 3, 4];
        let mut output = [0; 32];
        let length =
            encode_receive_indication(0, 0, 6, 0, 120, 1 << 7, &frame, &mut output).unwrap();
        assert_eq!(length, 22);
        assert_eq!(read_u16(&output, 0), Ok(22));
        assert_eq!(read_u16(&output, 2), Ok(0x0804));
        assert_eq!(read_u32(&output, 4), Ok(0));
        assert_eq!(read_u16(&output, 8), Ok(6));
        assert_eq!(output[10], 0);
        assert_eq!(output[11], 120);
        assert_eq!(read_u32(&output, 12), Ok(1 << 7));
        assert_eq!(&output[16..22], &frame);
    }

    #[test]
    fn scan_complete_matches_driver_layout() {
        let mut output = [0xaa; 12];
        let len = encode_scan_complete_indication(0, 1, 13, 0x1234, &mut output).unwrap();

        assert_eq!(len, 12);
        assert_eq!(Header::parse(&output).unwrap().base_id(), 0x0806);
        assert_eq!(&output[4..8], &[0; 4]);
        assert_eq!(&output[8..12], &[1, 13, 0x34, 0x12]);
    }

    #[test]
    fn configuration_response_matches_driver_layout() {
        let mut output = [0xaa; 44];
        let station_id = [0, 1, 2, 3, 4, 5];
        let len = encode_configuration_response(
            station_id,
            [
                TxPowerRange {
                    min_power_level: -160,
                    max_power_level: 272,
                    stepping: 0,
                },
                TxPowerRange {
                    min_power_level: -160,
                    max_power_level: 212,
                    stepping: 0,
                },
            ],
            &mut output,
        )
        .unwrap();

        assert_eq!(len, 44);
        assert_eq!(
            Header::parse(&output).unwrap().base_id(),
            CONFIGURATION_RESP_ID
        );
        assert_eq!(&output[4..8], &[0; 4]);
        assert_eq!(&output[8..14], &station_id);
        assert_eq!(output[14], 1);
        assert_eq!(&output[16..20], &0x3fff_u32.to_le_bytes());
        assert_eq!(read_u32(&output, 20).unwrap(), (-160_i32) as u32);
        assert_eq!(read_u32(&output, 24).unwrap(), 272);
        assert_eq!(read_u32(&output, 28).unwrap(), 0);
        assert_eq!(read_u32(&output, 32).unwrap(), (-160_i32) as u32);
        assert_eq!(read_u32(&output, 36).unwrap(), 212);
        assert_eq!(read_u32(&output, 40).unwrap(), 0);
    }

    #[test]
    fn xr819_multi_tx_confirm_prefixes_count_and_packs_entries() {
        let mut output = [0xaa_u8; 72];
        assert_eq!(
            encode_multi_tx_confirm_header(TxConfirmFormat::Xr819, 2, &mut output),
            Ok(72)
        );
        assert_eq!(&output[..4], &[72, 0, 0x1e, 0x04]);
        assert_eq!(&output[4..8], &2_u32.to_le_bytes());
        encode_tx_confirm_entry(
            TxConfirmFormat::Xr819,
            TxConfirmation {
                packet_id: 0x1111_2222,
                status: 0,
                tx_rate: 19,
                ack_failures: 2,
                flags: 1,
                rate_try: [3, 4, 5],
            },
            8,
            &mut output,
        )
        .unwrap();
        encode_tx_confirm_entry(
            TxConfirmFormat::Xr819,
            TxConfirmation {
                packet_id: 0x3333_4444,
                status: 0x0b,
                tx_rate: 21,
                ack_failures: 6,
                flags: 2,
                rate_try: [7, 8, 9],
            },
            40,
            &mut output,
        )
        .unwrap();
        assert_eq!(&output[8..12], &0x1111_2222_u32.to_le_bytes());
        assert_eq!(&output[40..44], &0x3333_4444_u32.to_le_bytes());
        assert_eq!(&output[44..48], &0x0b_u32.to_le_bytes());
        assert_eq!(output[48], 21);
        assert_eq!(output[49], 6);
        assert_eq!(&output[50..52], &2_u16.to_le_bytes());
        assert_eq!(
            encode_multi_tx_confirm_header(TxConfirmFormat::Xr819, 0, &mut output),
            Err(Error::InvalidLength)
        );
    }

    #[test]
    fn cw1200_multi_tx_confirm_packs_20_byte_entries() {
        let mut output = [0xaa_u8; 48];
        assert_eq!(
            encode_multi_tx_confirm_header(TxConfirmFormat::Cw1200, 2, &mut output),
            Ok(48)
        );
        for (index, packet_id) in [0x1111_2222_u32, 0x3333_4444].into_iter().enumerate() {
            encode_tx_confirm_entry(
                TxConfirmFormat::Cw1200,
                TxConfirmation {
                    packet_id,
                    status: 0,
                    tx_rate: 21,
                    ack_failures: 1,
                    flags: 0,
                    rate_try: [7, 8, 9],
                },
                8 + index * 20,
                &mut output,
            )
            .unwrap();
        }
        assert_eq!(&output[28..32], &0x3333_4444_u32.to_le_bytes());
        // Media and queue delay stay zero.
        assert_eq!(&output[20..28], &[0; 8]);
    }

    #[test]
    fn read_mib_response_rejects_lengths_that_do_not_fit_the_wire_header() {
        let data = std::vec![0_u8; u16::MAX as usize - 11];
        let mut output = std::vec![0_u8; data.len() + 12];
        assert_eq!(
            encode_read_mib_data_response(0, 0xff00, &data, &mut output),
            Err(Error::OutputTooSmall)
        );
    }

    #[test]
    fn unsupported_read_mib_and_join_confirmations_are_length_correct() {
        let mut read_mib = [0xaa; 12];
        assert_eq!(
            encode_read_mib_response(STATUS_FAILURE, 0x1006, &mut read_mib).unwrap(),
            12
        );
        assert_eq!(
            Header::parse(&read_mib).unwrap().base_id(),
            READ_MIB_RESP_ID
        );
        assert_eq!(read_u32(&read_mib, 4).unwrap(), STATUS_FAILURE);
        assert_eq!(read_u16(&read_mib, 8).unwrap(), 0x1006);
        assert_eq!(read_u16(&read_mib, 10).unwrap(), 0);

        let mut join = [0xaa; 16];
        assert_eq!(
            encode_join_response(STATUS_FAILURE, -160, 200, &mut join).unwrap(),
            16
        );
        assert_eq!(Header::parse(&join).unwrap().base_id(), JOIN_RESP_ID);
        assert_eq!(read_u32(&join, 4).unwrap(), STATUS_FAILURE);
        assert_eq!(read_u32(&join, 8).unwrap(), (-160_i32) as u32);
        assert_eq!(read_u32(&join, 12).unwrap(), 200);
    }

    #[test]
    fn join_request_matches_linux_wire_layout() {
        let mut payload = [0_u8; JoinRequest::PAYLOAD_LEN];
        payload[0] = 1;
        payload[2..4].copy_from_slice(&6_u16.to_le_bytes());
        payload[4..10].copy_from_slice(&[0x02, 1, 2, 3, 4, 5]);
        payload[0x0d] = 1;
        payload[0x0e] = 2;
        payload[0x10..0x14].copy_from_slice(&4_u32.to_le_bytes());
        payload[0x14..0x18].copy_from_slice(b"test");
        payload[0x34..0x38].copy_from_slice(&100_u32.to_le_bytes());
        payload[0x38..0x3c].copy_from_slice(&7_u32.to_le_bytes());

        let request = JoinRequest::parse(&payload).unwrap_or(JoinRequest {
            mode: 0,
            band: 1,
            channel_number: 0,
            bssid: [0; 6],
            atim_window: 1,
            preamble_type: 1,
            probe_for_join: false,
            dtim_period: 0,
            flags: 0xff,
            ssid: &[],
            beacon_interval: 0,
            basic_rate_set: 0,
        });
        assert!(request.supported_sta_shape());
        assert_eq!(request.channel_number, 6);
        assert_eq!(request.ssid, b"test");
        assert_eq!(request.basic_rate_set, 7);
    }

    #[test]
    fn cw1200_tx_confirm_has_complete_driver_shape() {
        let mut output = [0xff_u8; 24];
        assert_eq!(
            encode_tx_confirm(
                TxConfirmFormat::Cw1200,
                TxConfirmation::simple(0x1234_5678, STATUS_FAILURE, 0, 0),
                &mut output
            ),
            Ok(24)
        );
        assert_eq!(&output[..4], &[24, 0, 4, 4]);
        assert_eq!(&output[4..8], &0x1234_5678_u32.to_le_bytes());
        assert_eq!(&output[8..12], &STATUS_FAILURE.to_le_bytes());
        assert!(output[12..].iter().all(|value| *value == 0));
    }

    #[test]
    fn xr819_tx_confirm_is_36_bytes_with_rate_and_failures() {
        let mut output = [0xff_u8; 36];
        assert_eq!(
            encode_tx_confirm(
                TxConfirmFormat::Xr819,
                TxConfirmation::simple(0x1234_5678, 0, 21, 6),
                &mut output
            ),
            Ok(36)
        );
        assert_eq!(&output[..4], &[36, 0, 4, 4]);
        assert_eq!(output[12], 21);
        assert_eq!(output[13], 6);
        assert!(output[14..].iter().all(|value| *value == 0));
    }

    #[test]
    fn tx_confirm_rejects_short_output() {
        let mut output = [0_u8; 23];
        assert_eq!(
            encode_tx_confirm(
                TxConfirmFormat::Cw1200,
                TxConfirmation::simple(1, 0, 0, 0),
                &mut output
            ),
            Err(Error::OutputTooSmall)
        );
    }

    #[test]
    fn tx_request_strips_optional_alignment_before_management_frame() {
        let mut payload = [0_u8; TxRequest::PAYLOAD_HEADER_LEN + 2 + 24];
        payload[..4].copy_from_slice(&0x1234_5678_u32.to_le_bytes());
        payload[4] = 6;
        payload[5] = 3;
        payload[7] = 0x80;
        payload[22..24].copy_from_slice(&0x00b0_u16.to_le_bytes());
        payload[26..32].copy_from_slice(&[0x02, 1, 2, 3, 4, 5]);

        let request = TxRequest::parse(&payload).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(request.packet_id, 0x1234_5678);
        assert_eq!(request.max_tx_rate, 6);
        assert_eq!(request.queue_id, 3);
        assert_eq!(&request.frame[..2], &0x00b0_u16.to_le_bytes());
        assert!(request.is_unicast_management());
    }

    #[test]
    fn tx_request_recognizes_unicast_qos_data() {
        let mut payload = [0_u8; TxRequest::PAYLOAD_HEADER_LEN + 34];
        payload[TxRequest::PAYLOAD_HEADER_LEN..][..2].copy_from_slice(&0x0188_u16.to_le_bytes());
        payload[TxRequest::PAYLOAD_HEADER_LEN + 4..][..6]
            .copy_from_slice(&[0x20, 5, 0xb6, 0xff, 1, 0x43]);
        payload[TxRequest::PAYLOAD_HEADER_LEN + 26..][..8]
            .copy_from_slice(&[0xaa, 0xaa, 0x03, 0, 0, 0, 0x88, 0x8e]);

        let request = TxRequest::parse(&payload).unwrap();
        assert!(!request.is_unicast_management());
        assert!(request.is_unicast_data());
        assert!(request.is_unicast_eapol());

        assert!(!request.is_unicast_null_data());

        // Ordinary IP data carrying EAPOL LLC/SNAP bytes deeper in the body must not match.
        let mut fake = [0_u8; TxRequest::PAYLOAD_HEADER_LEN + 64];
        fake[TxRequest::PAYLOAD_HEADER_LEN..][..2].copy_from_slice(&0x0188_u16.to_le_bytes());
        fake[TxRequest::PAYLOAD_HEADER_LEN + 4..][..6]
            .copy_from_slice(&[0x20, 5, 0xb6, 0xff, 1, 0x43]);
        fake[TxRequest::PAYLOAD_HEADER_LEN + 26..][..8]
            .copy_from_slice(&[0xaa, 0xaa, 0x03, 0, 0, 0, 0x08, 0x00]);
        fake[TxRequest::PAYLOAD_HEADER_LEN + 40..][..8]
            .copy_from_slice(&[0xaa, 0xaa, 0x03, 0, 0, 0, 0x88, 0x8e]);
        assert!(!TxRequest::parse(&fake).unwrap().is_unicast_eapol());

        payload[TxRequest::PAYLOAD_HEADER_LEN..][..2].copy_from_slice(&0x01c8_u16.to_le_bytes());
        let qos_null = TxRequest::parse(&payload).unwrap();
        assert!(!qos_null.is_unicast_data());
        assert!(qos_null.is_unicast_null_data());
        // A power save notice: null function with the PM bit.
        payload[TxRequest::PAYLOAD_HEADER_LEN..][..2].copy_from_slice(&0x1148_u16.to_le_bytes());
        assert!(TxRequest::parse(&payload).unwrap().is_unicast_null_data());
    }

    #[test]
    fn configuration_request_borrows_dpd_data() {
        let mut payload = [0; 27];
        write_u32(&mut payload, 0, 512);
        write_u32(&mut payload, 4, 1024);
        write_u32(&mut payload, 8, 2347);
        write_u16(&mut payload, 12, 15);
        write_u16(&mut payload, 14, 1);
        payload[16..22].copy_from_slice(&[0, 1, 2, 3, 4, 5]);
        write_u16(&mut payload, 22, 5);
        payload[24..].copy_from_slice(&[0xc0, 1, 2]);

        let request = ConfigurationRequest::parse(&payload).unwrap();
        assert_eq!(request.station_id, [0, 1, 2, 3, 4, 5]);
        assert_eq!(request.dpd_data, &[0xc0, 1, 2]);
    }
}
