#![no_std]
#![cfg(feature = "xr819")]
// Host builds compile the hardware-free half for tests; items only the ARM
// firmware calls are dead there. The ARM build still reports real dead code.
#![cfg_attr(not(target_arch = "arm"), allow(dead_code))]

#[cfg(test)]
extern crate std;

pub mod activity;
pub mod ap;
pub(crate) mod backoff;
pub mod beacon_filter;
pub mod beacon_loss;
#[cfg(target_arch = "arm")]
pub mod command;
pub mod configuration;
pub mod counters;
pub mod cpu;
pub mod crypto;
pub mod deadline;
pub mod download;
pub mod exception;
#[cfg(target_arch = "arm")]
pub mod firmware;
pub mod frame;
pub mod global;
pub mod hif;
mod init_data;
pub mod interrupts;
pub mod signal;
/// Halts the firmware.
///
/// Use where continuing past the detected condition would corrupt state the
/// firmware cannot repair. Two measured examples: returning instead of halting
/// in `radio::release()` when a slot falls outside the FIFO stalls the release
/// head permanently and left 3 of 4 runs unable to associate; skipping the halt
/// in `publish_host_class0_slot` let execution proceed with an unusable pipe and
/// stopped frame acceptance outright (`pending` 20, `used` 0, `TXed` 4).
///
/// The host gets an exception indication naming the file and line, so a halt
/// is never silent.
#[macro_export]
macro_rules! halt_always {
    () => {
        $crate::exception::halt_at(file!(), line!())
    };
}

pub mod join;
pub(crate) mod key_change;
pub mod loader;
pub mod mac;
pub mod mmio;
pub mod packet_ram;
pub mod phy;
pub mod platform;
pub mod power_save;
pub mod radio;
pub mod rate_policy;
#[cfg(target_arch = "arm")]
mod runtime;
pub mod rx_ba;
pub(crate) mod rx_model;
pub mod rx_reorder;
pub mod scan;
pub mod tx;
#[cfg(test)]
mod untrusted_input;
pub mod vif;
pub mod wsm;
