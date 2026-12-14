//! Access point mode. The host driver sends START, then the beacon and
//! probe-response templates, then BEACON_TRANSMIT; from then on the MAC
//! sends the beacon template at every target beacon transmission time
//! (TBTT, a multiple of the beacon interval on the TSF).
//!
//! Each beacon is armed shortly before its TBTT: the descriptor in response
//! command 3, pointer slot 0 and the TBTT in MAC `0x0e08` (`mac::arm_beacon`).
//! The MAC reports the TBTT with event bit 26 (`tx::event`), after which the
//! next one is armed.

/// How long before its TBTT a beacon is armed (vendor
/// `beacon_schedule_next`).
const PREPARE_US: u64 = 4_000;

/// Give up on the TBTT event this long after the TBTT.
const EVENT_TIMEOUT_US: u64 = 10_000;

/// The access point the host started.
pub struct AccessPoint {
    bss: Option<Bss>,
}

struct Bss {
    interface: u8,
    interval_us: u64,
    /// While beaconing: the leased packet-RAM buffer for the beacon frame.
    beacon_lease: Option<crate::tx::BeaconLease>,
    /// The beacon in the MAC: its TBTT, the TBTT event count when it was
    /// armed, and whether it announces buffered group frames.
    armed: Option<(u64, u32, bool)>,
    /// The host has not yet been told to release the advertised group frames.
    multicast_start_owed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApError {
    NotStarted,
    Join(crate::join::JoinError),
    /// The beacon buffer is in use by an internal frame.
    Busy,
}

impl Default for AccessPoint {
    fn default() -> Self {
        Self::new()
    }
}

impl AccessPoint {
    pub const fn new() -> Self {
        Self { bss: None }
    }

    /// START: become an access point on `interface`.
    #[cfg(target_arch = "arm")]
    pub fn start(
        &mut self,
        engine: &crate::tx::TxEngine,
        crypto: &mut crate::crypto::Crypto,
        radio: &mut crate::radio::Radio,
        station_id: Option<[u8; 6]>,
        interface: crate::vif::Interface,
        request: &crate::wsm::StartRequest<'_>,
    ) -> Result<(), ApError> {
        let own_mac = crate::join::validate_ap_start(engine, station_id, interface, request)
            .map_err(ApError::Join)?;
        self.stop(engine);
        crate::join::activate_ap(engine, crypto, radio, own_mac, interface, request)
            .map_err(ApError::Join)?;
        self.bss = Some(Bss {
            interface: interface.index(),
            interval_us: u64::from(request.beacon_interval.max(1)) * 1024,
            beacon_lease: None,
            armed: None,
            multicast_start_owed: false,
        });
        Ok(())
    }

    /// BEACON_TRANSMIT: beacon or stop beaconing. Stopping is idempotent.
    #[cfg(target_arch = "arm")]
    pub fn set_beaconing(
        &mut self,
        engine: &crate::tx::TxEngine,
        enable: bool,
    ) -> Result<(), ApError> {
        let Some(bss) = self.bss.as_mut() else {
            return if enable {
                Err(ApError::NotStarted)
            } else {
                Ok(())
            };
        };
        match (enable, bss.beacon_lease.is_some()) {
            (true, false) => {
                let lease = engine.lease_beacon_buffer().ok_or(ApError::Busy)?;
                bss.beacon_lease = Some(lease);
                crate::mac::start_beaconing(0);
            }
            (false, true) => bss.stop_beaconing(engine),
            _ => {}
        }
        Ok(())
    }

    /// RESET: no longer an access point.
    pub fn stop(&mut self, engine: &crate::tx::TxEngine) {
        if let Some(mut bss) = self.bss.take() {
            bss.stop_beaconing(engine);
        }
    }

    /// Once per pass: arm the next beacon when its TBTT is near.
    #[cfg(target_arch = "arm")]
    pub fn service(
        &mut self,
        configuration: &mut crate::configuration::Configuration,
        tbtt_events: u32,
    ) {
        let Some(bss) = self.bss.as_mut() else {
            return;
        };
        let Some(buffer) = bss
            .beacon_lease
            .as_ref()
            .map(crate::tx::BeaconLease::buffer)
        else {
            return;
        };
        let Some(tbtt) = bss.prepare_at(crate::mac::tsf(), tbtt_events) else {
            return;
        };
        if let Some((true, multicast)) = configuration
            .with_beacon(tbtt / bss.interval_us, |template| {
                load_beacon(bss.interface, buffer, template)
            })
        {
            crate::mac::arm_beacon(tbtt);
            bss.armed = Some((tbtt, tbtt_events, multicast));
        }
    }

    /// Whether a multicast-start indication is owed; `published` clears it.
    pub fn multicast_start_owed(&self) -> bool {
        self.bss
            .as_ref()
            .is_some_and(|bss| bss.multicast_start_owed)
    }

    pub fn multicast_start_published(&mut self) {
        if let Some(bss) = &mut self.bss {
            bss.multicast_start_owed = false;
        }
    }

    /// Microseconds until [`Self::service`] has work.
    #[cfg(target_arch = "arm")]
    pub fn wake_in(&self, has_beacon_template: bool) -> Option<u32> {
        let bss = self.bss.as_ref().filter(|bss| bss.beacon_lease.is_some())?;
        let tsf = crate::mac::tsf();
        let due = match bss.armed {
            Some((tbtt, ..)) => tbtt + EVENT_TIMEOUT_US,
            None if has_beacon_template => {
                next_tbtt(tsf, bss.interval_us).saturating_sub(PREPARE_US)
            }
            None => return None,
        };
        Some(due.saturating_sub(tsf).min(u64::from(u32::MAX)) as u32)
    }
}

impl Bss {
    fn prepare_at(&mut self, tsf: u64, events: u32) -> Option<u64> {
        if let Some((tbtt, armed_events, multicast)) = self.armed {
            if events != armed_events {
                self.multicast_start_owed |= multicast;
            } else if tsf < tbtt + EVENT_TIMEOUT_US {
                return None;
            } else {
                #[cfg(target_arch = "arm")]
                crate::mac::disarm_beacon();
            }
            self.armed = None;
        }
        let tbtt = next_tbtt(tsf, self.interval_us);
        (tbtt - tsf <= PREPARE_US).then_some(tbtt)
    }

    fn stop_beaconing(&mut self, engine: &crate::tx::TxEngine) {
        if let Some(lease) = self.beacon_lease.take() {
            #[cfg(target_arch = "arm")]
            crate::mac::disarm_beacon();
            engine.release_beacon_buffer(lease);
        }
        self.armed = None;
        self.multicast_start_owed = false;
    }
}

/// The first TBTT after `tsf`: TBTTs are the multiples of the interval.
const fn next_tbtt(tsf: u64, interval_us: u64) -> u64 {
    tsf - tsf % interval_us + interval_us
}

/// Copy the beacon template's frame to `buffer` and describe it to the MAC.
#[cfg(target_arch = "arm")]
fn load_beacon(interface: u8, buffer: u32, template: &[u8]) -> bool {
    let frame = &template[4..];
    if frame.len() > crate::tx::INTERNAL_FRAME_CAPACITY {
        return false;
    }
    crate::tx::copy_to_packet_ram(buffer, frame);
    let sequence_slot = crate::mac::low_mac().pas(interface).slot_bits.get() & 1;
    crate::mac::build_beacon_descriptor(
        buffer,
        frame.len() as u16,
        template[1],
        u16::from_le_bytes([frame[0], frame[1]]),
        sequence_slot,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multicast_belongs_to_one_beaconing_lifetime() {
        let engine = crate::tx::TxEngine::new();
        let mut b = Bss {
            interface: 0,
            interval_us: 102_400,
            beacon_lease: None,
            armed: None,
            multicast_start_owed: false,
        };
        assert_eq!(b.prepare_at(102_399, 7), Some(102_400));
        b.armed = Some((102_400, 7, true));
        assert_eq!(b.prepare_at(102_401, 7), None);
        b.prepare_at(112_400, 7); // timeout, not an acknowledgment
        assert!(!b.multicast_start_owed);
        b.armed = Some((204_800, 7, true));
        b.prepare_at(204_801, 8);
        assert!(b.multicast_start_owed);
        b.stop_beaconing(&engine); // output still blocked
        b.prepare_at(307_199, 8);
        assert!(!b.multicast_start_owed);
        b.armed = Some((307_200, 8, false));
        b.prepare_at(307_201, 9);
        assert!(!b.multicast_start_owed);
    }

    #[test]
    fn tbtts_are_the_multiples_of_the_interval() {
        assert_eq!(next_tbtt(0, 102_400), 102_400);
        assert_eq!(next_tbtt(102_399, 102_400), 102_400);
        assert_eq!(next_tbtt(102_400, 102_400), 204_800);
    }
}
