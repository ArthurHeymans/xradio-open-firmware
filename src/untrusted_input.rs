//! Input the firmware does not control must never panic it: a panic halts
//! the chip until the host reloads it. Host commands and MIB writes come
//! from the driver; frames come from anyone in radio range.
//!
//! Debug builds also catch arithmetic overflow, which the release build
//! would wrap silently.

use crate::beacon_filter::BeaconFilter;
use crate::configuration::{Configuration, SddCalibration};
use crate::crypto::Crypto;
use crate::power_save::{self, StationPowerSave};
use crate::rate_policy::{self, RatePolicies};
use crate::signal::SignalMonitor;
use crate::wsm::{self, Request};
use proptest::collection::vec;
use proptest::prelude::*;
use std::vec::Vec;

const REQUEST_IDS: [u16; 20] = [
    wsm::CONFIGURATION_REQ_ID,
    wsm::RESET_REQ_ID,
    wsm::READ_MIB_REQ_ID,
    wsm::WRITE_MIB_REQ_ID,
    wsm::START_SCAN_REQ_ID,
    wsm::STOP_SCAN_REQ_ID,
    wsm::SET_PM_REQ_ID,
    wsm::UPDATE_IE_REQ_ID,
    wsm::TX_REQ_ID,
    wsm::JOIN_REQ_ID,
    wsm::ADD_KEY_REQ_ID,
    wsm::REMOVE_KEY_REQ_ID,
    wsm::SWITCH_CHANNEL_REQ_ID,
    wsm::SET_BSS_PARAMS_REQ_ID,
    wsm::TX_QUEUE_PARAMS_REQ_ID,
    wsm::EDCA_PARAMS_REQ_ID,
    wsm::START_REQ_ID,
    wsm::BEACON_TRANSMIT_REQ_ID,
    wsm::MAP_LINK_REQ_ID,
    0x0001,
];

const MIB_IDS: [u16; 17] = [
    0x1006,
    0x1007,
    wsm::MIB_ID_PEER_HT,
    wsm::MIB_ID_DOT11_CURRENT_TX_POWER_LEVEL,
    wsm::MIB_ID_TEMPLATE_FRAME,
    wsm::MIB_ID_RX_FILTER,
    wsm::MIB_ID_BEACON_FILTER_TABLE,
    wsm::MIB_ID_BEACON_FILTER_ENABLE,
    wsm::MIB_ID_RCPI_RSSI_THRESHOLD,
    wsm::MIB_ID_BLOCK_ACK_POLICY,
    wsm::MIB_ID_SET_ASSOCIATION_MODE,
    wsm::MIB_ID_SET_UAPSD_INFORMATION,
    wsm::MIB_ID_DISABLE_BSSID_FILTER,
    wsm::MIB_ID_GROUP_ADDRESSES_TABLE,
    wsm::MIB_ID_COUNTERS_TABLE,
    wsm::MIB_ID_PRIVATE_TX_BA_SESSION,
    rate_policy::MIB_ID_SET_TX_RATE_RETRY_POLICY,
];

/// Random bytes, sometimes behind a frame control the firmware acts on.
fn frame() -> impl Strategy<Value = Vec<u8>> {
    let frame_control = prop::sample::select(
        &[
            0x0080_u16, 0x0050, 0x00d0, 0x0084, 0x0094, 0x0088, 0x0188, 0x0288, 0x4188, 0x0048,
        ][..],
    );
    prop_oneof![
        vec(any::<u8>(), 0..120),
        (frame_control, vec(any::<u8>(), 0..200)).prop_map(|(control, rest)| {
            let mut frame = control.to_le_bytes().to_vec();
            frame.extend(rest);
            frame
        }),
    ]
}

/// A START_SCAN whose counts match its length, with SSID lengths and channel
/// times mostly in range and the rest random. Random bytes alone almost
/// never get past the parser and the channel timing check.
fn start_scan() -> impl Strategy<Value = Vec<u8>> {
    (0_u8..=48, 0_u8..=2)
        .prop_flat_map(|(channels, ssids)| {
            let len = 12 + 16 * usize::from(channels) + 36 * usize::from(ssids);
            (Just((channels, ssids)), vec(any::<u8>(), len))
        })
        .prop_map(|((channels, ssids), mut payload)| {
            payload[9] = channels;
            payload[10] = ssids;
            for channel in payload[12..12 + 16 * usize::from(channels)]
                .as_chunks_mut::<16>()
                .0
            {
                // Minimum and maximum dwell, in time units.
                let min = u32::from(channel[4]).max(1);
                channel[4..8].copy_from_slice(&min.to_le_bytes());
                let max = min + u32::from(channel[8]);
                channel[8..12].copy_from_slice(&max.to_le_bytes());
            }
            let ssids_at = 12 + 16 * usize::from(channels);
            for ssid in payload[ssids_at..].as_chunks_mut::<36>().0 {
                let len = u32::from(ssid[0] % 34);
                ssid[..4].copy_from_slice(&len.to_le_bytes());
            }
            payload
        })
}

/// The SDD file the repository ships, with bytes overwritten and the end cut.
fn sdd() -> impl Strategy<Value = Vec<u8>> {
    const SDD: &[u8] = include_bytes!("../firmware/sdd_xr819.bin");
    (vec((0..SDD.len(), any::<u8>()), 0..8), 0..=SDD.len()).prop_map(|(edits, len)| {
        let mut sdd = SDD.to_vec();
        for (at, byte) in edits {
            sdd[at] = byte;
        }
        sdd.truncate(len);
        sdd
    })
}

fn host_request(id: u16, payload: &[u8]) {
    let mut configuration = Configuration::new();
    let mut crypto = Crypto::new();
    match Request::parse(id, payload) {
        Request::StartScan(Ok(scan)) => {
            for if_id in 0..4 {
                let _ = crate::scan::Scan::new().begin(&scan, if_id);
            }
            for index in 0..usize::from(scan.num_channels) + 2 {
                let _ = scan.channel(index);
            }
            for index in 0..usize::from(scan.num_ssids) + 2 {
                let _ = scan.ssid(index);
            }
        }
        Request::Tx(Ok(tx)) => {
            let _ = (
                tx.is_unicast(),
                tx.is_unicast_management(),
                tx.is_unicast_eapol(),
                tx.takes_data_path(),
                tx.is_unicast_data(),
                tx.is_group_data(),
                tx.is_unicast_null_data(),
                tx.is_unicast_control(),
            );
        }
        Request::Join(Ok(join)) => {
            let _ = join.supported_sta_shape();
        }
        Request::UpdateIe(Ok(update)) => {
            configuration.update_template_elements(update.what, update.count, update.elements);
        }
        Request::AddKey(Ok(key)) => {
            for if_id in 0..3 {
                let _ = crypto.add_key(if_id, &key);
            }
        }
        Request::RemoveKey(Ok(key)) => crypto.remove_key(key.index),
        _ => {}
    }
}

fn write_mib(mib_id: u16, data: &[u8]) {
    let mut configuration = Configuration::new();
    for interface in 0..3 {
        let _ = configuration.retain_protection_mib(interface, mib_id, data);
    }
    let _ = configuration.retain_interface_mib(mib_id, data);
    let _ = configuration.with_beacon(u64::from(data.first().copied().unwrap_or(0)), |beacon| {
        beacon.len()
    });
    for frame_type in 0..8 {
        let _ = configuration.template(frame_type);
    }
    let mut filter = BeaconFilter::new();
    let _ = filter.set_table(data);
    let _ = filter.set_control(data);
    let _ = filter.set_rx_filter(data);
    let _ = filter.set_bssid_filter(data);
    let _ = SignalMonitor::new().configure(data);
    let _ = StationPowerSave::new().set_beacon_period(data);
    let _ = RatePolicies::new().install(data);
}

fn received_frame(frame: &[u8], now: u32) {
    if let Some(header) = crate::frame::Header::parse(frame) {
        let _ = (
            header.type_subtype(),
            header.is_data(),
            header.from_ds(),
            header.to_ds(),
            header.more_data(),
            header.group_addressed(),
        );
    }
    if let Some(data) = crate::frame::QosData::parse(frame) {
        let _ = (data.tid(), data.sequence());
    }
    if let Some(request) = crate::frame::BlockAckRequest::parse(frame) {
        let _ = (request.tid(), request.ssn());
    }
    if let Some(block_ack) = crate::tx::ampdu::parse_block_ack(frame) {
        let _ = block_ack.acknowledges(now as u16 & 0x0fff);
    }
    let own = [2, 0, 0, 0, 0, 1];
    let peer = frame.get(10..16).map_or([0; 6], |a| a.try_into().unwrap());
    for decrypted in [false, true] {
        let _ = crate::tx::ba::parse(frame, own, peer, decrypted);
    }
    let _ = crate::crypto::is_protected_eapol(frame);
    let _ = power_save::beacon_timing(frame, now);
    let _ = power_save::tim(frame);
    let mut ps = StationPowerSave::new();
    ps.set_aid(u16::from(frame.last().copied().unwrap_or(1)));
    ps.on_beacon(frame, now);
    ps.on_association_request(frame, peer);
    let mut filter = BeaconFilter::new();
    let _ = filter.set_control(&[1, 0, 0, 0]);
    let _ = filter.forward(frame);
    let _ = filter.forward(frame);
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 2048,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    #[cfg_attr(miri, ignore)]
    fn host_commands_never_panic(
        id in prop_oneof![prop::sample::select(&REQUEST_IDS[..]), any::<u16>()],
        payload in vec(any::<u8>(), 0..400),
    ) {
        host_request(id, &payload);
    }

    #[test]
    #[cfg_attr(miri, ignore)]
    fn scan_requests_never_panic(payload in start_scan()) {
        host_request(wsm::START_SCAN_REQ_ID, &payload);
    }

    #[test]
    #[cfg_attr(miri, ignore)]
    fn mib_writes_never_panic(
        mib_id in prop_oneof![prop::sample::select(&MIB_IDS[..]), any::<u16>()],
        data in prop_oneof![vec(any::<u8>(), 0..200), frame()],
    ) {
        write_mib(mib_id, &data);
    }

    #[test]
    #[cfg_attr(miri, ignore)]
    fn received_frames_never_panic(frame in frame(), now in any::<u32>()) {
        received_frame(&frame, now);
    }

    #[test]
    #[cfg_attr(miri, ignore)]
    fn sdd_files_never_panic(sdd in sdd()) {
        let mut calibration = SddCalibration::ZERO;
        calibration.apply(&sdd);
        for element in 0..=255 {
            let _ = crate::configuration::sdd_element(&sdd, element);
        }
        for channel in 0..16 {
            for element in [0x30, 0x31] {
                let _ = calibration.channel_threshold_correction(element, u16::from(channel));
            }
            let _ = calibration.channel_calibration_values(channel, 0);
            let _ = calibration.mode0_channel_calibration(channel);
        }
    }
}
