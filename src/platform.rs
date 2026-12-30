//! XR819 platform setup performed before the vendor HIF initializer.
//!
//! Inspired by the startup routines at 0x000009e0, 0x000056d8, 0x0000572a,
//! 0x000058b6, and 0x00000bb0. Interrupt
//! callback registration is kept separate because the Rust handlers do not
//! exist yet.

use crate::global::Global;
use crate::mmio::mac_objects;
use crate::packet_ram;
use clock_reset::Interface as _;
use core::cell::Cell;
use platform_control::Interface as _;
use rx_dma::Interface as _;
use system_control::Interface as _;
use timers::Interface as _;
use tock_registers::{
    Mmio32, Mmio32Nullable, Read, Write, register_bitfields, register_map, register_map_mmio32,
};

register_bitfields! {
    u32,
    /// Startup writes `0x0102_0418`, which leaves `ENABLE` clear; the
    /// receive path sets it later. To stop the engine, clear `ENABLE` and
    /// poll `ACTIVE` with a timeout. The other startup bits are not described.
    pub(crate) RxDmaControl [
        /// Packet DMA writes received frames into the RX FIFO.
        ENABLE OFFSET(0) NUMBITS(1) [],
        /// Still moving a frame; clears after ENABLE is dropped.
        ACTIVE OFFSET(23) NUMBITS(1) [],
    ],
    /// The memory probe and the DMA and clock set-up each flip two bits;
    /// neither pair's function is known.
    SystemControlBits [
        /// Set by DMA and clock set-up.
        BIT4 OFFSET(4) NUMBITS(1) [],
        /// Cleared by the memory probe.
        BIT5 OFFSET(5) NUMBITS(1) [],
        /// Set by the memory probe.
        BIT6 OFFSET(6) NUMBITS(1) [],
        /// Cleared by DMA and clock set-up.
        BIT7 OFFSET(7) NUMBITS(1) [],
    ],
    SystemStatusBits [
        /// Read after the probe sets `CONTROL` bit 6. If set, the firmware
        /// clears `SECONDARY_CONTROL` bit 6 and reads it again; if it has
        /// then cleared, the startup mode drops from 3 to 1.
        PROBE_RESULT OFFSET(5) NUMBITS(1) [],
    ],
    SecondaryControlBits [
        /// Cleared by DMA and clock set-up.
        BIT4 OFFSET(4) NUMBITS(1) [],
        /// Set during the memory probe; cleared again if
        /// `STATUS.PROBE_RESULT` reads set.
        BIT6 OFFSET(6) NUMBITS(1) [],
    ],
    WindowSelector [
        /// Remap window (0..7) read back through `WINDOW_VALUE`. The
        /// firmware preserves the other bits.
        WINDOW OFFSET(2) NUMBITS(3) [],
    ],
    /// One remap window descriptor, as the relocation arithmetic decodes it.
    /// Window 5's bits 11:0 and window 4's `HIGH` form a third page number
    /// that is relocated the same way.
    /// Window 0 doubles as the remap control word: when its bit 27 is clear
    /// the memory probe runs.
    RemapWindow [
        /// Preserved by relocation in windows 3 and 4; in window 5 it is part
        /// of the third page number.
        LOW OFFSET(0) NUMBITS(12) [],
        /// Page number. Windows 3 and 4 are relocated by adding `0x166`.
        PAGE OFFSET(12) NUMBITS(16) [],
        /// With window 5's bits 11:0, a third page number (window 4 only).
        HIGH OFFSET(28) NUMBITS(4) [],
    ],
    /// Both timers use this layout.
    TimerControl [
        /// Set in timer 1's one-shot start value. Not isolated from bit 6.
        BIT0 OFFSET(0) NUMBITS(1) [],
        /// Reads set once the one-shot has fired: observed in a test image;
        /// the firmware itself does not read it.
        FIRED OFFSET(1) NUMBITS(1) [],
        /// Set in timer 1's one-shot start value. Not isolated from bit 0.
        BIT6 OFFSET(6) NUMBITS(1) [],
        /// Set in both start values; starts the count (inferred).
        ENABLE OFFSET(7) NUMBITS(1) [],
    ],
    PlatformReady [
        /// Set once the clock/PLL block has settled. Polled at most
        /// `0x200` times.
        READY OFFSET(0) NUMBITS(1) [],
    ],
    PlatformClockStatus [
        /// Selects the `CLOCK_FLAGS` value: `0x0c02` when clear, `0x0042`
        /// when set.
        SELECT OFFSET(3) NUMBITS(1) [],
    ],
    /// Updated twice during bring-up. The first update must come before
    /// platform preparation.
    PlatformConfiguration [
        /// Cleared by the first update.
        BIT0 OFFSET(0) NUMBITS(1) [],
        /// Set by DMA and clock set-up when no remap window is present.
        BIT17 OFFSET(17) NUMBITS(1) [],
        /// Set with bit 17.
        BIT20 OFFSET(20) NUMBITS(1) [],
        /// Set by the first update.
        BIT23 OFFSET(23) NUMBITS(1) [],
    ],
}

register_map_mmio32! {
    /// The MAC's RX packet DMA (MAC block 0x0600).
    pub(crate) rx_dma {
        /// Enable and activity.
        0x00 => control: RxDmaControl::Register { Read, Write },
        /// FIFO offset just past the newest frame written.
        0x04 => producer: u32 { Read, Write },
        /// FIFO offset up to which the firmware has released frames.
        0x08 => consumer: u32 { Read, Write },
        /// Written `0x80`, before `CONTROL`.
        0x0c => configuration_0c: u32 { Write },
        0x10 => _,
        /// Written 7.
        0x1c => configuration_1c: u32 { Write },
        /// Written `0x3000_0000`.
        0x20 => configuration_20: u32 { Write },
    }
}

const RX_DMA_OFFSET: usize = 0x0600;

pub(crate) fn rx_dma() -> rx_dma::Real<Mmio32> {
    unsafe { rx_dma::Real::new(Mmio32::from_addr(mac_register(RX_DMA_OFFSET))) }
}

register_map_mmio32! {
    clock_reset {
        0x00 => _,
        /// Written `0x200` once, during DMA and clock set-up. The stack must be
        /// in DTCM; see the transition on this page.
        0x04 => control_04: u32 { Write },
        /// Selects the remap window read through `WINDOW_VALUE`.
        0x08 => window_selector: WindowSelector::Register { Read, Write },
        0x0c => _,
        /// The memory probe ORs in `0x0018_0200` and restores the saved value
        /// afterwards.
        0x18 => feature_control: u32 { Read, Write },
        0x1c => _,
        /// The selected remap window. All eight are sampled once at startup.
        0x2c => window_value: RemapWindow::Register { Read },
        0x30 => _,
        /// DMA and clock set-up ORs in `0x00f0_0000`.
        0x40 => mask_40: u32 { Read, Write },
        /// Interrupt set-up ANDs with `0x7fff_f777`, clearing bits 31, 11, 7
        /// and 3.
        0x44 => mask_44: u32 { Read, Write },
        /// Interrupt set-up ANDs with `0x777f_ffff`; DMA and clock set-up
        /// later ORs in `0xf0`.
        0x48 => mask_48: u32 { Read, Write },
    },

    system_control {
        /// Flipped by the memory probe and by DMA and clock set-up.
        0x00 => control: SystemControlBits::Register { Read, Write },
        /// Probe result.
        0x04 => status: SystemStatusBits::Register { Read },
        /// Second control word used by the same two paths.
        0x08 => secondary_control: SecondaryControlBits::Register { Read, Write },
    },

    /// Two timers on a 80 MHz clock divided down to 1 MHz (`prescale`
    /// 0x4f). Timer 0 runs free and is the firmware's clock; timer 1 counts
    /// down `load` microseconds once and then raises IRQ 6.
    timers {
        /// Written `0xffff_ffff`, so timer 0 free-runs.
        0x00 => timer0_load: u32 { Write },
        /// Microseconds, counting up. The firmware's only clock; wraps after
        /// 2³² µs (71.6 minutes).
        0x04 => now: u32 { Read },
        /// Written `0x80` to start timer 0.
        0x08 => timer0_control: TimerControl::Register { Write },
        0x0c => _,
        /// `0x4f`: 80 MHz divided to 1 MHz.
        0x10 => timer0_prescale: u32 { Write },
        /// One-shot delay in microseconds.
        0x14 => timer1_load: u32 { Write },
        0x18 => _,
        /// One-shot control: `0xc1` starts, 0 stops. Read back only in a test
        /// image.
        0x1c => timer1_control: TimerControl::Register { Write },
        /// Written 0.
        0x20 => timer1_mode: u32 { Write },
        /// `0x4f`, as for timer 0.
        0x24 => timer1_prescale: u32 { Write },
    },

    platform_control {
        0x00 => _,
        /// DMA and clock set-up writes `0x0004_0090`. Not a CPU-form DTCM
        /// address; the encoding is unknown.
        0x58 => shared_pointer: u32 { Write },
        0x5c => _,
        /// PHY controller run and halt (inferred). DMA and clock set-up writes `0x10`;
        /// RF start-up writes `0x11` and then 1 if bit 0 reads clear;
        /// stopping the radio, or dozing the receiver, writes `0x10` again.
        0x64 => power_control: u32 { Read, Write },
        0x68 => _,
        /// Clock/PLL settle flag.
        0x80 => ready_status: PlatformReady::Register { Read },
        /// `0x0c02` or `0x0042`, chosen by `CLOCK_STATUS` bit 3.
        0x84 => clock_flags: u32 { Write },
        0x88 => _,
        /// Read once to choose the `CLOCK_FLAGS` value.
        0x94 => clock_status: PlatformClockStatus::Register { Read },
        0x98 => _,
        /// Written 6.
        0x9c => parameter_9c: u32 { Write },
        /// Written 31.
        0xa0 => parameter_a0: u32 { Write },
        0xa4 => _,
        /// Clear bit 0 and set bit 23 before platform preparation; later OR
        /// in `0x0012_0000` if no remap window is present.
        0xbc => configuration: PlatformConfiguration::Register { Read, Write },
    },

    /// Nine words the vendor writes once, after subsystem initialization
    /// and before it enables interrupts. Replaying them changed nothing
    /// measurable, so their meaning is unproven and the firmware does not
    /// write them.
    interrupt_routing {
        0x00 => _,
        /// Written `0x000`.
        0x10 => route_10: u32 { Write },
        /// Written `0x3fd`.
        0x14 => route_14: u32 { Write },
        /// Written `0x3fa`.
        0x18 => route_18: u32 { Write },
        /// Written `0x3ff`.
        0x1c => route_1c: u32 { Write },
        /// Written `0x01b`.
        0x20 => route_20: u32 { Write },
        /// Written `0x05b`.
        0x24 => route_24: u32 { Write },
        /// Written `0x0b6`.
        0x28 => route_28: u32 { Write },
        /// Written `0x10a`.
        0x2c => route_2c: u32 { Write },
        /// Written `0x12c`.
        0x30 => route_30: u32 { Write },
    }
}

const CLOCK_RESET_BASE: usize = 0x0aa8_0000;
/// The vendor's interrupt routing words; the firmware does not write them.
#[allow(dead_code)]
const INTERRUPT_ROUTING_BASE: usize = 0x0abb_0000;
const SYSTEM_CONTROL_BASE: usize = 0x0a98_0000;
const TIMERS_BASE: usize = 0x0ac0_0000;
const PLATFORM_CONTROL_BASE: usize = 0x0ac8_0000;

const MAC_REGISTER_BASE: usize = 0x09c0_0000;
const AES_REGISTER_BASE: usize = 0x09c5_0000;
const TX_RING_REGISTER_BASE: usize = 0x09c6_0000;
const TX_RING_STRIDE: usize = 0x80;

/// Address one register in the sparse MAC/packet-DMA register aperture.
pub const fn mac_register(offset: usize) -> usize {
    MAC_REGISTER_BASE + offset
}

/// Base of the decoded AES register block.
pub const fn aes_register_base() -> usize {
    AES_REGISTER_BASE
}

/// Address a register in one of the four hardware TX rings.
pub const fn tx_ring_register(pipe: usize, offset: usize) -> usize {
    debug_assert!(pipe < 4);
    TX_RING_REGISTER_BASE + pipe * TX_RING_STRIDE + offset
}

/// Address a register by its offset in the complete hardware TX-ring aperture.
pub const fn tx_ring_register_offset(offset: usize) -> usize {
    TX_RING_REGISTER_BASE + offset
}

#[unsafe(no_mangle)]
#[used]
pub static REMAP_DEBUG_INDEX: u32 = 0;

fn clock_reset() -> clock_reset::Real<Mmio32> {
    unsafe { clock_reset::Real::new(Mmio32::from_addr(CLOCK_RESET_BASE)) }
}

fn system_control() -> system_control::Real<Mmio32> {
    unsafe { system_control::Real::new(Mmio32::from_addr(SYSTEM_CONTROL_BASE)) }
}

fn timers() -> timers::Real<Mmio32> {
    unsafe { timers::Real::new(Mmio32::from_addr(TIMERS_BASE)) }
}

fn platform_control() -> platform_control::Real<Mmio32> {
    unsafe { platform_control::Real::new(Mmio32::from_addr(PLATFORM_CONTROL_BASE)) }
}

/// Startup facts sampled by `initialize_runtime_state` and
/// `prepare_memory_and_interrupts`. The vendor keeps them as words in its
/// scheduler island; the ones nothing reads (0x08..0x18) are not kept.
struct BootState {
    /// Vendor boot halfword `+0x12`: 1 from the reset word `0x0001_9600`,
    /// then 1 or 3 once memory setup has probed the system status.
    startup_mode: Cell<u16>,
    remap_windows_present: Cell<bool>,
    remap_windows: [Cell<u32>; 8],
}

static BOOT_STATE: Global<BootState> = Global::new(BootState {
    startup_mode: Cell::new(1),
    remap_windows_present: Cell::new(false),
    remap_windows: [const { Cell::new(0) }; 8],
});

fn boot() -> &'static BootState {
    &BOOT_STATE
}

register_map! {
    /// One word known only by its address. The nullable bus spares computed
    /// addresses a null check.
    #[bus(Mmio32Nullable)]
    word: u32 { Read, Write },
}

/// The word at `address`. Not for packet RAM: see [`mac_objects`].
fn register32(address: usize) -> word::Real<Mmio32Nullable> {
    // SAFETY: this module passes always-mapped device registers and one word
    // of the vendor's high SRAM, which Rust does not own.
    unsafe { word::Real::new(Mmio32Nullable::from_addr(address)) }
}

fn post_code(_value: u32) {}

/// Exact vendor IRQ 26 callback at `0x00007e3c`, run from the polled service
/// loop.
fn packet_dma_irq26() {
    let status = register32(0x09c0_0e34);
    status.set(status.get() & 0x1f00_0003);
}

/// Startup state the platform and HIF routines expect after `.bss` has been
/// zeroed.
pub fn initialize_runtime_state() {
    let boot = boot();
    boot.startup_mode.set(1);
    boot.remap_windows_present.set(false);
}

/// Free-running microsecond timer. The vendor adds a DTCM offset that is
/// always zero.
pub fn timer_now() -> u32 {
    timers().now().get()
}

/// Timer 1's interrupt source.
const TIMER1_IRQ: u32 = 6;

/// Sleeps until an interrupt source is pending, at most `limit_us`, unless
/// the IRQ handler already recorded one.
///
/// IRQ is masked across the check and the wait, as the vendor's scheduler
/// does: a source that becomes pending after the check still ends the wait,
/// and the handler records it once IRQ is unmasked again. Timer 1 wakes
/// the CPU without the handler ever seeing it.
#[cfg(target_arch = "arm")]
pub fn wait_for_event(limit_us: u32) {
    critical_section::with(|_| {
        if crate::interrupts::raised() {
            return;
        }
        let timers = timers();
        timers.timer1_control().set(0);
        timers.timer1_load().set(limit_us);
        timers.timer1_control().set(0xc1);
        crate::cpu::wait_for_interrupt();
        timers.timer1_control().set(0);
        crate::interrupts::acknowledge(1 << TIMER1_IRQ);
    });
}

/// One of the eight hardware remap windows sampled at startup. Windows 3..5
/// are stored relocated, as the vendor does.
pub fn remap_window(index: usize) -> u32 {
    assert!(index < 8);
    boot().remap_windows[index].get()
}

/// At least one remap window was nonzero at startup.
pub fn remap_windows_present() -> bool {
    boot().remap_windows_present.get()
}

/// Startup mode chosen by `prepare_memory_and_interrupts`: 1 or 3.
pub fn startup_mode() -> u16 {
    boot().startup_mode.get()
}

/// Samples and records the eight hardware remap windows (`FUN_00015944`).
fn sample_remap_windows() {
    let clock = clock_reset();
    let selector = clock.window_selector().get() & !0x1c;
    let mut any = 0;

    for index in 0..8 {
        clock
            .window_selector()
            .set(selector | ((index as u32) << 2));
        let value = clock.window_value().get();
        any |= value;
        boot().remap_windows[index].set(value);
    }

    boot().remap_windows_present.set(any != 0);
    if any == 0 {
        return;
    }

    let windows = &boot().remap_windows;
    let window_3 = windows[3].get();
    let window_4 = windows[4].get();
    let window_5 = windows[5].get();
    let relocated_3 = ((window_3 & 0x0fff_ffff) >> 12).wrapping_add(0x166);
    let relocated_4 = ((window_4 & 0x0fff_ffff) >> 12).wrapping_add(0x166);
    let relocated_high = (window_4 >> 28 | window_5 << 4).wrapping_add(0x166);

    windows[3].set((window_3 & 0xf000_0fff) | (relocated_3 << 12));
    windows[4].set((window_4 & 0x0000_0fff) | (relocated_4 << 12) | (relocated_high << 28));
    windows[5].set((window_5 & 0xffff_f000) | ((relocated_high & 0xffff) >> 4));
}

/// Applies the control update at `firmware_main_initialize + 0x0c` before
/// `FUN_000009e0`: clear bit 0 and set bit 23 at `0x0ac800bc`.
pub fn prepare_main_control() {
    let platform = platform_control();
    platform
        .configuration()
        .set((platform.configuration().get() & !1) | 0x0080_0000);
}

/// Inspired by `FUN_000009e0`, including interrupt-controller initialization.
///
/// This leaves CPU IRQ/FIQ masked and does not install any firmware handlers.
pub fn prepare_memory_and_interrupts() {
    sample_remap_windows();

    let clock = clock_reset();
    let system = system_control();
    let remap_control = if remap_windows_present() {
        remap_window(0)
    } else {
        0
    };

    if remap_control & 0x0800_0000 == 0 {
        boot().startup_mode.set(3);
        let saved_features = clock.feature_control().get();
        clock.feature_control().set(saved_features | 0x0018_0200);
        system
            .control()
            .set((system.control().get() & !0x20) | 0x40);
        system
            .secondary_control()
            .set(system.secondary_control().get() | 0x40);

        if system.status().get() & 0x20 != 0 {
            system
                .secondary_control()
                .set(system.secondary_control().get() & !0x40);
            if system.status().get() & 0x20 == 0 {
                boot().startup_mode.set(1);
            }
        }
        clock.feature_control().set(saved_features);
    }

    let timers = timers();
    timers.timer0_load().set(u32::MAX);
    timers.timer0_prescale().set(0x4f);
    timers.timer0_control().set(0x80);
    timers.timer1_prescale().set(0x4f);
    timers.timer1_mode().set(0);

    crate::interrupts::reset();

    clock.mask_44().set(clock.mask_44().get() & 0x7fff_f777);
    clock.mask_48().set(clock.mask_48().get() & 0x777f_ffff);
}

/// Reproduces the hardware-visible part of `0x00000a74 -> 0xfff019aa`.
/// The vendor performs this between platform preparation and DMA/clock setup.
///
/// `0x0a90_0000` is the vendor's debug console UART, which the board does
/// not wire out. The vendor also takes its IRQs: 0, "transmit holding
/// register empty", which is pending for as long as nothing is sent, and
/// 2, receive. Its print routine enables IRQ 0 only while it has output.
/// This firmware prints nothing and leaves both disabled: a source that is
/// always pending would end every wait for interrupt at once.
pub fn prepare_high_platform_support() {
    // 0x00000a74 followed by the hardware effects of 0xfff019aa.
    register32(0xfff0_32ec).set(1);
    register32(0x0a90_0004).set(0x2b);
}

/// Inspired by the hardware portion of `FUN_00000bb0` and `FUN_000058b6`.
pub fn prepare_dma_and_clocks() {
    post_code(0x444d_4300);
    let system = system_control();
    let clock = clock_reset();
    let platform = platform_control();

    system
        .control()
        .set((system.control().get() & !0x80) | 0x10);
    system
        .secondary_control()
        .set(system.secondary_control().get() & !0x10);
    post_code(0x444d_4301);
    clock.mask_48().set(clock.mask_48().get() | 0xf0);
    clock.mask_40().set(clock.mask_40().get() | 0x00f0_0000);
    post_code(0x444d_4302);

    platform.shared_pointer().set(0x0004_0090);
    platform.power_control().set(0x10);
    if !remap_windows_present() {
        platform
            .configuration()
            .set(platform.configuration().get() | 0x0012_0000);
    }
    post_code(0x444d_4303);

    // Preserve the exact 0x00000bb0 transition. Loss of the 0x0900ff98 alias
    // after this write is not evidence that the CPU stopped executing.
    post_code(0x444d_4331);
    clock.control_04().set(0x200);
    post_code(0x444d_4332);
    platform.parameter_a0().set(31);
    post_code(0x444d_4333);
    platform.parameter_9c().set(6);
    // The vendor also registers a handler for source 4 here. This firmware
    // has none, so the source stays disabled.
    post_code(0x444d_4304);

    let mut attempts = 0;
    while platform.ready_status().get() & 1 == 0 && attempts < 0x200 {
        attempts += 1;
    }
    post_code(0x444d_4305);

    post_code(0x444d_4306);

    // The vendor also records the chosen clock parameters in DTCM; nothing
    // reads them back.
    let alternate = platform.clock_status().get() & 8 == 0;
    platform
        .clock_flags()
        .set(if alternate { 0x0c02 } else { 0x0042 });
    post_code(0x444d_4307);
}

/// Inspired by the fixed packet-memory/DMA register setup reached through
/// `FUN_000000f6`, `FUN_000000bc`, `FUN_0000f608`, `FUN_0000f4f4`, and
/// `FUN_0000fcfe` before the vendor startup indication is queued.
/// Vendor `0x00000c38`, `0x00000a88`, and `0x00000b88`, called in this
/// order after HIF activation and before `0x000009ac`.
pub fn register_post_activation_interrupts() {
    // Timer 1 and the AES engine. The vendor also registers source 21,
    // which this firmware has no handler for.
    for irq in [6, 18, 20] {
        crate::interrupts::enable(irq);
    }
}

/// Register the sources inspired by the tail of vendor `fw_subsystem_init`
/// after packet-DMA and MAC/RX setup is complete.
pub fn register_packet_dma_interrupts() {
    crate::interrupts::enable(26);
    // Vendor IRQ 27 calls `event_send_error_0x34`; it stays disabled until
    // that path is implemented.
}

/// Services vendor IRQ 26 while this firmware intentionally keeps CPU IRQ/FIQ
/// masked. This reproduces the generic demultiplexer's acknowledge-before-
/// callback order instead of merely registering a callback that cannot run.
pub fn service_masked_packet_dma_interrupt() -> bool {
    const IRQ26: u32 = 1 << 26;
    if crate::interrupts::take(IRQ26) == 0 {
        return false;
    }
    packet_dma_irq26();
    crate::interrupts::rearm(IRQ26);
    true
}

pub fn prepare_mac_receive_hardware() {
    let control = 0x09c0_0040;
    for (offset, value) in [
        (0x000, 0x8000_ffd4),
        (0x004, 0x8000_ffc4),
        (0x008, 0x8000_ffb4),
        (0x00c, 0x8000_efe4),
        (0x010, 0x8000_ff84),
        (0x014, 0x8000_ff94),
        (0x018, 0x0000_ff80),
        (0x01c, 0x0000_8f88),
        (0x020, 0x0000_2020),
        (0x024, 0x0000_4040),
        (0x028, 0x0000_4000),
        (0x02c, 0x0004_0101),
    ] {
        register32(0x09c0_0000 + offset).set(value);
    }
    for (offset, value) in [
        (0x060, 0x0010_0101),
        (0x064, 0x8018_6000),
        (0x068, 0x0002_ff00),
        (0x06c, 0x0003_ff00),
        (0x070, 0x0000_ff74),
        (0x074, 0x0084_0604),
        (0x078, 0x0001_8080),
        (0x07c, 0x801a_0202),
        (0x080, 0x801d_0100),
        (0x084, 0x000c_0202),
        (0x088, 0x000f_0100),
        (0x08c, 0x0018_0202),
        (0x090, 0x8600_e3e2),
        (0x094, 0x860a_3f1d),
        (0x0b4, 0x001b_0100),
        (0x0b8, 0x0000_0f00),
        (0x0bc, 0x0084_2624),
        (0x0c0, 0x8000_0000),
        (0x0c4, 0x0002_0000),
        (0x0c8, 0x0016_0000),
        (0x0cc, 0xc018_0000),
        (0x0d0, 0xc010_0000),
        (0x0d4, 0xc012_0000),
        (0x0e0, 0x0004_0000),
        (0x0e8, 0x800a_0000),
        (0x0f0, 0x0010_0000),
    ] {
        register32(control + offset).set(value);
    }

    let timing = 0x09c0_0200;
    for (offset, value) in [
        (0x010, 0x1900_0000),
        (0x014, 0x1c00_0000),
        (0x018, 0x1000_0000),
        (0x01c, 0x4000_0000),
        (0x020, 0x8000_0000),
        (0x028, 0x2000_0002),
        (0x02c, 0x0100_0004),
        // 0x230 and 0x260 look like DTCM addresses, but they are timing
        // values: any other value slows association (13-41 s instead of 2 s).
        (0x030, 0x0400_0004),
        (0x034, 0x0180_0010),
        (0x038, 0x0480_0010),
        (0x03c, 0x2000_1010),
        (0x040, 0x2000_0020),
        (0x044, 0x2000_1020),
        (0x048, 0x0200_0040),
        (0x04c, 0x0000_0800),
        (0x050, 0x2000_2080),
        (0x054, 0x2000_0001),
        (0x05c, 0x0100_0000),
        (0x060, 0x0400_0000),
        (0x064, 0x0000_c380),
        (0x068, 8),
        (0x06c, 0),
        (0x074, 0x2080_0010),
        (0x078, 0x2082_0080),
        (0x07c, 0x0000_2000),
        (0x098, 0),
        (0x0c0, 0),
        (0x0e4, 0),
        (0x0e8, 0x80),
        (0x0f0, 0x0002_0004),
        (0x0f4, 0x001e_0080),
        (0x0f8, 0x0006_0000),
        (0x0fc, 0x0067_0000),
    ] {
        register32(timing + offset).set(value);
    }
    register32(0x09c0_0a14).set(0);
    register32(0x09c0_0a18).set(0x8000);
    register32(0x09c0_0308).set(0x70);
    register32(0x09c0_02ec).set(4);
}

pub fn program_station_address(address: [u8; 6]) {
    for (index, value) in address.into_iter().enumerate() {
        let low_mac = crate::mac::low_mac();
        low_mac.own_mac[0][index].set(value);
        low_mac.own_mac[1][index].set(value);
        crate::vif::set_all_own_mac_byte(index, value);
    }
    let low = u32::from_le_bytes([address[0], address[1], address[2], address[3]]);
    let high = u32::from(u16::from_le_bytes([address[4], address[5]]));
    register32(0x09c0_0030).set(low);
    register32(0x09c0_0034).set(high);
    register32(0x09c0_0038).set(0x101);
    register32(0x09c0_0048).set(low);
    register32(0x09c0_004c).set(high);
    register32(0x09c0_0050).set(0x101);
}

pub fn prepare_packet_dma() {
    register32(0x0ab9_8040).set(0);
    register32(0x09c0_080c).set(0);

    // Vendor order, from `mac_hw_reset_regs` (`annotated-main.c:469-477`):
    // the auxiliary configuration at +0x0c goes in BEFORE the main control word
    // at +0x00, and the producer/consumer cursors are cleared only afterwards.
    // Our previous order wrote the control word first, exposing the controller
    // to stale +0x0c and cursor values across that transition. Final register
    // image is identical either way, so this only matters if +0x00 latches
    // internal routing state -- which is exactly what we are testing, since
    // vendor never leaks TX command-fetch bytes into the RX FIFO and we do.
    let dma = rx_dma();
    dma.configuration_0c().set(0x80);
    dma.control().set(0x0102_0418);
    dma.configuration_1c().set(7);
    dma.producer().set(0);
    dma.consumer().set(0);
    dma.configuration_20().set(0x3000_0000);

    register32(0x09c0_0200).set(0);
    register32(0x09c0_0204).set(0);
    register32(0x09c0_020c).set(3);
    register32(0x09c1_0000).set(0);
    register32(0x09c0_0a00).set(0x1030_0000);
    register32(0x09c0_0a04).set(0);
    register32(0x09c0_0a1c).set(0);
    post_code(0x5044_4d01);

    register32(0x09c0_0e00).set(0x4f00_004f);
    register32(0x09c0_0e04).set(0x0909_0000);
    for offset in (0x08..=0x2c).step_by(4) {
        register32(0x09c0_0e00 + offset).set(0);
    }
    // Vendor `tsf_hw_init` (`annotated-main.c:18643-18659`) clears +0xe34 to 0
    // and only then writes 3, producing a 0 -> 3 edge. We wrote 3 directly.
    // Not equivalent if the register has sticky or write-one-to-set semantics.
    register32(0x09c0_0e34).set(0);
    register32(0x09c0_0e38).set(0);
    register32(0x09c0_0e3c).set(0);
    register32(0x09c0_0e34).set(3);
    post_code(0x5044_4d02);

    register32(0x09c0_0e60).set(2);
    register32(0x09c0_0e80).set(0x100);
    register32(0x09c0_0e88).set(0xff);
    post_code(0x5044_4d21);

    for (first_pipe, second_pipe) in [(0, 1), (2, 3)] {
        register32(tx_ring_register(first_pipe, 0x0c)).set(unsafe {
            packet_ram::mac_packet_offset_unchecked(packet_ram::tx_command(first_pipe, 0))
        });
        register32(tx_ring_register(first_pipe, 0x10)).set(packet_ram::TX_COMMAND_SIZE as u32);
        register32(tx_ring_register(first_pipe, 0x14)).set(1);
        register32(tx_ring_register(second_pipe, 0x0c)).set(unsafe {
            packet_ram::mac_packet_offset_unchecked(packet_ram::tx_command(second_pipe, 0))
        });
        register32(tx_ring_register(second_pipe, 0x10)).set(packet_ram::TX_COMMAND_SIZE as u32);
        register32(tx_ring_register(second_pipe, 0x14)).set(1);
    }
    post_code(0x5044_4d22);

    // Tail of FUN_0000f4f4. The earlier failure here was caused by keeping the
    // Rust stack in the 0xfffxxxxx window across the 0x0aa80004 transition;
    // with the vendor low SRAM stack, this packet-memory window is accessible.
    // Vendor `mac_hw_init_pipes` calls `phy_set_band_reg(1)` before it
    // publishes the automatic-response command list. Keep that ordering: the
    // final register/RAM image is identical, but +0xe8c may latch response-list
    // interpretation across the transition.
    register32(0x09c0_0e8c).set(0xbf);
    post_code(0x5044_4d03);
    let list_base = packet_ram::automatic_response_list().start;
    let list = mac_objects(list_base);
    list.write32(list_base, 0x4e14_0000);
    for index in 0..33 {
        list.write32(
            list_base + 4 + index * 4,
            0x2200_0000 | unsafe { packet_ram::mac_packet_offset_unchecked(list_base) },
        );
    }
    list.write32(list_base + 4 + 33 * 4, 0xf000_0000);
    post_code(0x5044_4d23);

    // Hardware-visible head of FUN_00000044, called here by FUN_000000f6.
    register32(0x09c0_1300).set(0);
    register32(0x09c0_1300).set(0x0100_0000);
    for index in 0..4 {
        let slot = 0x09c0_0060 + index * 0x0c;
        register32(slot).set(u32::MAX);
        register32(slot + 4).set(0xff);
        register32(slot + 8).set(0xff);
    }
    post_code(0x5044_4d04);

    // Vendor `hif_dbg_ctx_init` (`annotated-main.c:19298-19313`) writes the
    // base/control register at +0x00 LAST, after its parameters. We wrote it
    // first, which transiently publishes whatever +0x04..+0x10 held.
    register32(0x09c0_1404).set(0);
    register32(0x09c0_1408).set(0);
    register32(0x09c0_140c).set(0x7ff);
    register32(0x09c0_1410).set(0);
    register32(0x09c0_1400).set(0);
    post_code(0x5044_4d05);

    post_code(0x5044_4d06);
}

/// Vendor `0x9ac -> 0xc80 -> 0x1a2b0`, immediately before startup
/// indication construction.
pub fn enable_packet_controller() {
    register32(0x09c0_1000).set(1);
}

/// Performs the side-effect read and ready check from `FUN_00000ab4`.
///
/// This must run after [`prepare_dma_and_clocks`]. A bounded form is used for
/// bring-up so a bad prerequisite cannot trap the experiment indefinitely.
pub fn try_activate_hif(max_polls: u32) -> bool {
    crate::hif::try_activate(max_polls)
}
