//! Minimal XR819 host-interface descriptor transport.
//!
//! Hardware descriptor and packet-RAM addresses follow the XR819 interface.
//! CPU-only queue ownership is native Rust state rather than a mirror of the
//! vendor firmware's fixed DTCM globals.

use crate::global::Global;
use crate::packet_ram;
use crate::radio::{PendingIndication, RxToken};
use descriptor::Interface as _;
use hif_shared::Interface as _;
use rx_shared::Interface as _;
use tock_registers::{Mmio32, Read, RegisterArray, Write, register_bitfields, register_map_mmio32};

register_bitfields![
    u32,
    /// The firmware writes `((length + 1) & 0x1ffe) | 1` with the sequence,
    /// which rounds the length up to even and sets `OWN`.
    DescriptorControl [
        /// Set to hand the descriptor to the engine; the engine clears it
        /// once it has fetched the descriptor.
        OWN OFFSET(0) NUMBITS(1) [],
        /// Transfer length in 2-byte units.
        LENGTH OFFSET(1) NUMBITS(12) [],
        /// Bits 14:13 of the message's WSM ID, before the firmware rewrites
        /// the ID's sequence number.
        SEQUENCE OFFSET(13) NUMBITS(2) []
    ],
    HifControl [
        /// Written `0x7ff`, or `0x7f7` if bit 10 of this register already
        /// reads set before the write. The firmware records the written value
        /// ANDed with `0x7f8` but does not apply it to output lengths.
        LENGTH_MASK OFFSET(0) NUMBITS(11) []
    ],
    /// Only these two causes schedule work.
    HifStatus [
        /// A firmware-to-host transfer finished.
        TX_DONE OFFSET(1) NUMBITS(1) [],
        /// A host-to-firmware message is ready.
        RX_READY OFFSET(2) NUMBITS(1) []
    ],
    HifStartup [
        /// Polled until clear before the startup indication is sent. The
        /// agent that clears it has not been identified.
        WAIT OFFSET(10) NUMBITS(1) []
    ]
];

register_map_mmio32! {
    descriptor {
        /// Bus address of the buffer (`cpu & 0xf6ff_ffff`).
        0x00 => address: u32 { Read, Write },
        /// Length, ownership and sequence.
        0x04 => control: DescriptorControl::Register { Read, Write },
    },

    rx_shared {
        /// Host-to-firmware descriptors. Descriptors 0–29 start with the
        /// `0x660`-byte input buffers and 30 and 31 start empty; as the
        /// firmware returns buffers it refills the ring in turn, so all 32
        /// come into use.
        0x00 => descriptors: [descriptor; 32],
    },

    hif_shared {
        /// Firmware-to-host descriptors. Each points at a `0x180`-byte output
        /// buffer or, for a received frame, straight at its RX FIFO slot.
        0x00 => tx: [descriptor; 4],
        /// Length mask.
        0x20 => control: HifControl::Register { Read, Write },
        /// Pending causes; raise IRQ 13.
        0x24 => status: HifStatus::Register { Read },
        /// Write the causes read from `STATUS` to clear them. Re-arming IRQ 13
        /// before every cause is acknowledged loses events.
        0x28 => interrupt_ack: HifStatus::Register { Write },
        /// Bus address of the fatal-exception message buffer.
        0x2c => emergency_address: u32 { Read, Write },
        /// Descriptor control word for the fatal-exception message.
        0x30 => emergency_control: DescriptorControl::Register { Read, Write },
        /// Startup handshake.
        0x34 => startup_status: HifStartup::Register { Read },
        0x38 => _,
        /// Read once during the host handshake; the value is discarded.
        0x40 => activation: u32 { Read },
    }
}

const RX_DESCRIPTOR_BASE: usize = 0x0ab0_0000;
const TX_DESCRIPTOR_BASE: usize = 0x0ab0_0100;
const RX_BUFFER_SIZE: usize = packet_ram::HIF_INPUT_SIZE;
const RX_BUFFER_COUNT: usize = packet_ram::HIF_INPUT_COUNT;

/// Size of each of the four linker-owned HIF output buffers. The exact pre-HIF
/// clock transition makes this packet-memory bank CPU-accessible.
pub const SHARED_BUFFER_SIZE: usize = packet_ram::HIF_OUTPUT_SIZE;
const REQUEST_PAYLOAD_CAPACITY: usize = RX_BUFFER_SIZE - 4;

#[inline(always)]
unsafe fn known_dma_bus_address(cpu_address: usize) -> u32 {
    // Fixed linker-owned HIF roots satisfy the packet-RAM contract by
    // construction. Dynamic queue addresses use the checked Option directly.
    unsafe { packet_ram::packet_dma_bus_address_unchecked(cpu_address) }
}

const fn owned_descriptor_length(length: u16) -> u32 {
    ((length as u32).wrapping_add(1) & 0x1ffe) | 1
}

const fn tx_ring_has_capacity(producer: u32, consumer: u32) -> bool {
    producer.wrapping_sub(consumer) < 4
}

const OUTPUT_QUEUE_DEPTH: u32 = 64;

struct SharedSlot(u8);

impl SharedSlot {
    fn address(&self) -> usize {
        packet_ram::hif_output(self.0.into())
    }
}

struct SharedSlots {
    used: [bool; 4],
}

impl SharedSlots {
    fn reserve(&mut self) -> Option<SharedSlot> {
        let slot = self.used.iter().position(|used| !used)?;
        self.used[slot] = true;
        Some(SharedSlot(slot as u8))
    }

    fn release(&mut self, slot: SharedSlot) {
        self.used[usize::from(slot.0)] = false;
    }
}

enum OutputBacking {
    Radio(RxToken),
    Shared(SharedSlot),
}

const fn output_queue_has_capacity(producer: u32, consumer: u32) -> bool {
    producer.wrapping_sub(consumer) < OUTPUT_QUEUE_DEPTH
}

fn response_storage_available(producer: u32, consumer: u32, shared_slots_in_use: &[bool]) -> bool {
    output_queue_has_capacity(producer, consumer) && shared_slots_in_use.iter().any(|used| !*used)
}

const fn descriptor_sequence(header_id: u16) -> u32 {
    ((header_id >> 13) & 3) as u32
}

#[derive(Debug, Eq, PartialEq)]
pub struct RequestReleaseToken {
    buffer_address: u32,
}

impl RequestReleaseToken {
    pub const fn buffer_address(&self) -> u32 {
        self.buffer_address
    }
}

/// Exclusive ownership of one detached host-to-firmware packet-RAM buffer.
///
/// Payload borrows are tied to this value, and consuming it is the only way to
/// obtain the token that returns the buffer to the HIF RX ring.
pub struct RequestBuffer {
    buffer_address: u32,
    payload_length: u16,
}

impl RequestBuffer {
    pub const fn buffer_address(&self) -> u32 {
        self.buffer_address
    }

    pub fn payload(&self) -> &[u8] {
        unsafe {
            core::slice::from_raw_parts(
                self.buffer_address.wrapping_add(4) as *const u8,
                usize::from(self.payload_length),
            )
        }
    }

    pub fn into_release(self) -> RequestReleaseToken {
        RequestReleaseToken {
            buffer_address: self.buffer_address,
        }
    }
}

pub struct ReceivedRequest {
    pub id: u16,
    /// Header bits 6..9: the peer a request concerns in AP mode (TX, RESET,
    /// MAP_LINK), 0 otherwise.
    pub link_id: u8,
    pub buffer: RequestBuffer,
}

/// Firmware-owned HIF ring cursors formerly stored in the vendor DTCM record
/// at `0x040098fc`.
pub struct HifRingState {
    tx_queued: u32,
    tx_reclaimed: u32,
    rx_producer: u32,
    rx_consumer: u32,
    tx_consumer: u32,
    tx_length_mask: u32,
}

impl Default for HifRingState {
    fn default() -> Self {
        Self::new()
    }
}

impl HifRingState {
    pub const fn new() -> Self {
        Self {
            tx_queued: 0,
            tx_reclaimed: 0,
            rx_producer: 0,
            rx_consumer: 0,
            tx_consumer: 0,
            tx_length_mask: 0,
        }
    }
}

/// Firmware-owned packet-buffer queues formerly stored in the vendor DTCM
/// `HifSoftwareState` record at `0x04009754`.
///
/// Hardware consumes the descriptors and packet-RAM addresses, not this CPU
/// bookkeeping. Keeping it behind the unique `Transport` owner removes the
/// vendor address and prevents unrelated code from mutating queue ownership.
pub struct HifQueues {
    rx_buffers: [u32; 32],
    rx_released: u32,
    tx_buffers: [u32; 64],
}

impl Default for HifQueues {
    fn default() -> Self {
        Self::new()
    }
}

impl HifQueues {
    pub const fn new() -> Self {
        Self {
            rx_buffers: [0; 32],
            rx_released: 0,
            tx_buffers: [0; 64],
        }
    }
}

/// The firmware-to-host descriptor ring and the shared HIF registers.
fn tx_shared() -> hif_shared::Real<Mmio32> {
    // SAFETY: as for `rx_descriptor`.
    unsafe { hif_shared::Real::new(Mmio32::from_addr(TX_DESCRIPTOR_BASE)) }
}

/// Host-to-firmware descriptor `index`, a count that wraps around the ring.
fn rx_descriptor(index: u32) -> descriptor::Real<Mmio32> {
    // SAFETY: the HIF block's fixed register and descriptor window, always
    // mapped; its fields are registers, accessed volatilely only.
    let shared = unsafe { rx_shared::Real::new(Mmio32::from_addr(RX_DESCRIPTOR_BASE)) };
    shared
        .descriptors()
        .get((index & 31) as usize)
        .expect("masked to the ring")
}

/// Firmware-to-host descriptor `index`, a count that wraps around the ring.
fn tx_descriptor(index: u32) -> descriptor::Real<Mmio32> {
    tx_shared()
        .tx()
        .get((index & 3) as usize)
        .expect("masked to the ring")
}

/// Reads the activation word once, then polls startup status until the ready
/// bit clears or `max_polls` is exhausted.
pub(crate) fn try_activate(max_polls: u32) -> bool {
    let shared = tx_shared();
    let _ = shared.activation().get();
    for _ in 0..max_polls {
        if !shared.startup_status().is_set(HifStartup::WAIT) {
            return true;
        }
        core::hint::spin_loop();
    }
    false
}

/// A ring of RX FIFO tokens; as many fit as there are output descriptors.
struct ReturnedRx {
    tokens: [Option<RxToken>; 64],
    head: usize,
    len: usize,
}

impl ReturnedRx {
    const fn new() -> Self {
        Self {
            tokens: [const { None }; 64],
            head: 0,
            len: 0,
        }
    }

    fn push(&mut self, token: RxToken) {
        // The radio publishes at most 24 FIFO slots before it takes them back.
        if self.len == self.tokens.len() {
            crate::halt_always!();
        }
        let index = (self.head + self.len) % self.tokens.len();
        self.tokens[index] = Some(token);
        self.len += 1;
    }

    fn pop(&mut self) -> Option<RxToken> {
        let token = self.tokens[self.head].take()?;
        self.head = (self.head + 1) % self.tokens.len();
        self.len -= 1;
        Some(token)
    }
}

pub struct Transport {
    state: &'static mut HifRingState,
    queues: &'static mut HifQueues,
    shared: hif_shared::Real<Mmio32>,
    backing: [Option<OutputBacking>; OUTPUT_QUEUE_DEPTH as usize],
    /// RX FIFO slots the host has read, oldest first, for the radio to
    /// release ([`Transport::take_returned_rx`]).
    returned_rx: ReturnedRx,
    slots: SharedSlots,
    tx_completion_pending: bool,
    rx_request_pending: bool,
}

pub(crate) use crate::cpu::drain_write_buffer;

/// The HIF's interrupt source: host requests and finished host reads.
const HIF_IRQ: u32 = 1 << 13;

fn postcode(_value: u32) {}

#[derive(Clone, Copy)]
struct HifSequenceCounters {
    tx_producer: u32,
    emergency_skew: u32,
}

/// Sequence state shared with terminal exception publication.
///
/// Normal ring ownership remains inside `Transport`, but terminal exceptions
/// can occur without a borrow of it. Keeping only these two single-word
/// counters in one private static avoids exposing the complete HIF ring state
/// globally while preserving the vendor sequence calculation exactly.
static HIF_SEQUENCE: Global<core::cell::UnsafeCell<HifSequenceCounters>> =
    Global::new(core::cell::UnsafeCell::new(HifSequenceCounters {
        tx_producer: 0,
        emergency_skew: 0,
    }));

fn tx_producer() -> u32 {
    unsafe { (&raw const (*HIF_SEQUENCE.get()).tx_producer).read_volatile() }
}

fn set_tx_producer(value: u32) {
    unsafe { (&raw mut (*HIF_SEQUENCE.get()).tx_producer).write_volatile(value) };
}

fn reset_hif_sequence() {
    unsafe {
        HIF_SEQUENCE.get().write(HifSequenceCounters {
            tx_producer: 0,
            emergency_skew: 0,
        });
    }
}

/// Sequence skew applied to ordinary staged output.
///
/// # Safety
/// The caller must observe the firmware's single-core HIF sequencing rules.
pub unsafe fn emergency_sequence_skew() -> u32 {
    unsafe { (&raw const (*HIF_SEQUENCE.get()).emergency_skew).read_volatile() }
}

/// Claim the next WSM sequence for an emergency-channel message.
///
/// # Safety
/// The caller must own the emergency HIF channel.
unsafe fn next_emergency_sequence() -> u16 {
    unsafe {
        let counters = HIF_SEQUENCE.get();
        let skew = (&raw mut (*counters).emergency_skew);
        let current_skew = skew.read_volatile();
        let sequence = tx_producer().wrapping_add(current_skew);
        skew.write_volatile(current_skew.wrapping_add(1));
        (sequence & 7) as u16
    }
}

fn publish_emergency_descriptor(shared: hif_shared::Real<Mmio32>, length: u16) {
    shared
        .emergency_address()
        .set(unsafe { known_dma_bus_address(packet_ram::hif_output(0)) });
    shared
        .emergency_control()
        .set(u32::from(length).wrapping_add(1).wrapping_rem(1 << 13) | 1);
    drain_write_buffer();
}

/// cw1200 `wsm_handle_exception` layout: reason, 18 registers, 48-octet
/// name ("Firmware assert at <name>, line <register 1>").
const EXCEPTION_REGISTERS: usize = 18;
const EXCEPTION_NAME_LEN: usize = 48;

/// Publish a driver-readable WSM exception after the ordinary HIF ring can no
/// longer be trusted. The payload matches `wsm_handle_exception()` exactly.
///
/// # Safety
/// The fixed HIF shared registers and emergency packet buffer must still be
/// owned by this firmware. Callers must not reuse the buffer afterward.
unsafe fn publish_exception_now(registers: &[u32], name: &[u8]) {
    const MESSAGE_LENGTH: u16 = (4 + 4 + EXCEPTION_REGISTERS * 4 + EXCEPTION_NAME_LEN) as u16;
    let buffer = packet_ram::hif_output(0) as *mut u8;
    // The host counts every message it receives, including this one, against a
    // single WSM sequence and treats a mismatch as fatal:
    //   BH RX diag ... id=0800 seq=0/2 ... result=-5  ->  [BH] Fatal error
    // This path bypasses `stage_next_tx`, the only place sequence bits are
    // assigned, so it used to emit sequence 0 always. Harmless when halting,
    // fatal when the firmware carries on afterwards.
    let sequence = unsafe { next_emergency_sequence() };
    unsafe {
        buffer.cast::<u16>().write_volatile(MESSAGE_LENGTH);
        buffer
            .add(2)
            .cast::<u16>()
            .write_volatile(0x0800 | (sequence << 13));
        buffer.add(4).cast::<u32>().write_volatile(4);
        // Zero the tail so a short caller cannot publish stale buffer contents
        // as register values.
        for index in 0..EXCEPTION_REGISTERS {
            let value = registers.get(index).copied().unwrap_or(0);
            buffer
                .add(8 + index * 4)
                .cast::<u32>()
                .write_volatile(value);
        }
        for index in 0..EXCEPTION_NAME_LEN {
            buffer
                .add(8 + EXCEPTION_REGISTERS * 4 + index)
                .write_volatile(name.get(index).copied().unwrap_or(0));
        }
        let shared = tx_shared();
        publish_emergency_descriptor(shared, MESSAGE_LENGTH);
    }
}

/// Publishes unconditionally, for callers that are about to halt.
///
/// WSM id 0x0800 makes cw1200 tear the link down, which would be wrong for a
/// firmware that carries on, but every caller halts: suppressing it would
/// only remove the one diagnostic that identifies which detector fired.
/// Measured cost of getting this wrong: runs where the firmware answered
/// configuration, scanned, delivered 31 beacons, then went silent mid-join
/// with no record at all, leaving `BH status: terminated`, `Pending TX: 28`
/// and an unanswered WSM 0x0006 as the only evidence.
///
/// # Safety
/// The HIF shared registers and emergency output buffer must be accessible and
/// owned by this firmware. No other publisher may use them during this call.
/// The caller must halt without reusing the buffer now handed to the host.
pub unsafe fn publish_halting_exception(registers: &[u32], name: &[u8]) {
    unsafe { publish_exception_now(registers, name) };
}

/// Publish the terminal MAC-event diagnostic; the caller halts next.
///
/// # Safety
/// The fixed emergency HIF resources must still be owned by this firmware.
pub unsafe fn publish_mac_fatal_exception(registers: &[u32]) {
    unsafe { publish_halting_exception(registers, b"xr819-mac-event") };
}

impl Transport {
    /// Changes whenever a descriptor or shared buffer moves.
    pub fn activity(&self, activity: crate::activity::Activity) -> crate::activity::Activity {
        let state = &*self.state;
        let slots = self
            .slots
            .used
            .iter()
            .fold(0, |bits, used| bits << 1 | u32::from(*used));
        activity
            .with(state.tx_queued)
            .with(state.tx_reclaimed)
            .with(state.rx_producer)
            .with(state.rx_consumer)
            .with(state.tx_consumer)
            .with(self.returned_rx.len as u32)
            .with(slots)
            .with(u32::from(self.tx_completion_pending) | u32::from(self.rx_request_pending) << 1)
    }

    /// Initializes the fixed descriptor rings used by the XR819 HIF block.
    ///
    /// # Safety
    ///
    /// No other firmware may own the HIF or the fixed shared-memory regions.
    pub unsafe fn initialize(
        state: &'static mut HifRingState,
        queues: &'static mut HifQueues,
    ) -> Self {
        postcode(0x4849_4e00);
        let shared = tx_shared();

        *state = HifRingState {
            tx_queued: 0,
            tx_reclaimed: 0,
            rx_producer: RX_BUFFER_COUNT as u32,
            rx_consumer: 0,
            tx_consumer: 0,
            tx_length_mask: 0,
        };
        reset_hif_sequence();
        postcode(0x4849_4e01);

        for (index, buffer) in queues.rx_buffers.iter_mut().enumerate() {
            let descriptor = rx_descriptor(index as u32);
            postcode(0x4849_5100 | index as u32);
            if index < RX_BUFFER_COUNT {
                let address = packet_ram::hif_input(index);
                *buffer = address as u32;
                descriptor
                    .address()
                    .set(unsafe { known_dma_bus_address(address) });
                descriptor
                    .control()
                    .set((RX_BUFFER_SIZE as u32 + 1) & 0x1fff);
            } else {
                *buffer = 0;
                descriptor.address().set(0);
                descriptor.control().set(0);
            }
        }
        postcode(0x4849_4e02);
        postcode(0x4849_4e03);

        // Enable the HIF source in the hardware interrupt controller. CPU IRQs
        // remain masked, so no vendor software callback table is required.
        crate::interrupts::rearm(HIF_IRQ);
        postcode(0x4849_4e04);

        shared.interrupt_ack().set(0x07ff);
        postcode(0x4849_4e05);
        let control = if shared.control().get() & (1 << 10) != 0 {
            0x07f7
        } else {
            0x07ff
        };
        state.tx_length_mask = control & 0x07f8;
        shared.control().write(HifControl::LENGTH_MASK.val(control));
        postcode(0x4849_4e06);

        Self {
            state,
            queues,
            shared,
            backing: [const { None }; OUTPUT_QUEUE_DEPTH as usize],
            returned_rx: ReturnedRx::new(),
            slots: SharedSlots { used: [false; 4] },
            tx_completion_pending: false,
            rx_request_pending: false,
        }
    }

    /// Publishes through the dedicated descriptor used by the reference fatal
    /// exception path. This is a diagnostic for separating descriptor-ring
    /// failures from complete HIF-engine inactivity.
    pub fn publish_emergency(&self, length: u16) {
        publish_emergency_descriptor(self.shared, length);
    }

    /// Polls and acknowledges HIF status like the reference IRQ 13 handler
    /// before it dispatches the corresponding software events.
    pub fn service_interrupt(&mut self) -> u32 {
        // The status register holds the causes; the record only says the
        // handler masked IRQ 13, which stays masked until the causes are
        // acknowledged below.
        let raised = crate::interrupts::take(HIF_IRQ);
        let status = self.shared.status().get();
        if status != 0 {
            self.shared.interrupt_ack().set(status);
            // Vendor IRQ 13 schedules `hif_tx_confirm_drain()` only for HIF
            // status bit 1. A cleared descriptor control word alone is not a
            // transfer-completion notification: the engine may clear it after
            // fetching the descriptor but before the host finishes the read.
            self.tx_completion_pending |= status & (1 << 1) != 0;
            // Status bit 2 is the vendor request-ready notification. Descriptor
            // ownership can clear before the host-to-firmware DMA write is
            // complete, so request dispatch must be IRQ-gated as well.
            self.rx_request_pending |= status & (1 << 2) != 0;
            drain_write_buffer();
        }
        if raised != 0 {
            crate::interrupts::rearm(HIF_IRQ);
        }
        status
    }

    fn stage_next_tx(&mut self) {
        let staged = tx_producer();
        let reclaimed = self.state.tx_consumer;
        let queued = self.state.tx_queued;
        if staged == queued || !tx_ring_has_capacity(staged, reclaimed) {
            return;
        }

        let queue_slot = (staged & 63) as usize;
        let buffer_address = self.queues.tx_buffers[queue_slot] as usize;
        let Some(bus_address) = packet_ram::packet_dma_bus_address(buffer_address) else {
            return;
        };
        // Vendor staging reads MsgLen from the queued buffer rather than
        // retaining a separate length snapshot. This keeps descriptor and
        // mutable in-place response header ownership inseparable.
        let length = unsafe { (buffer_address as *const u16).read_volatile() };
        let header_id = unsafe { ((buffer_address + 2) as *const u16).read_volatile() };
        // Emergency-channel publications consume sequence numbers the host
        // counts, so ordinary output has to skip past them.
        let sequence =
            (((staged.wrapping_add(unsafe { emergency_sequence_skew() })) as u16) & 7) << 13;
        let sequenced_id = (header_id & 0x1fff) | sequence;
        unsafe { ((buffer_address + 2) as *mut u16).write_volatile(sequenced_id) };

        let descriptor = tx_descriptor(staged);
        descriptor.address().set(bus_address);
        let descriptor_control =
            owned_descriptor_length(length) | (descriptor_sequence(header_id) << 13);
        descriptor.control().set(descriptor_control);
        set_tx_producer(staged.wrapping_add(1));
    }

    fn reclaim_tx(&mut self) {
        if !self.tx_completion_pending {
            return;
        }
        self.tx_completion_pending = false;
        let producer = tx_producer();
        let mut consumer = self.state.tx_consumer;
        let mut queue_consumer = self.state.tx_reclaimed;
        while consumer != producer {
            if tx_descriptor(consumer).control().get() & 1 != 0 {
                break;
            }

            let queue_slot = (queue_consumer & 63) as usize;
            let buffer_address = self.queues.tx_buffers[queue_slot];
            let _header = if buffer_address == 0 {
                0
            } else {
                unsafe { (buffer_address as *const u32).read_volatile() }
            };

            consumer = consumer.wrapping_add(1);
            self.state.tx_consumer = consumer;
            // Preserve vendor `hif_tx_confirm_drain()` ordering exactly: make
            // the descriptor slot reusable and push its successor before
            // releasing the completed message's backing storage.
            self.stage_next_tx();

            queue_consumer = queue_consumer.wrapping_add(1);
            self.state.tx_reclaimed = queue_consumer;
            match self.backing[queue_slot]
                .take()
                .expect("queued descriptor has backing")
            {
                OutputBacking::Radio(token) => self.returned_rx.push(token),
                OutputBacking::Shared(slot) => self.slots.release(slot),
            }
            self.queues.tx_buffers[queue_slot] = 0;
        }
        drain_write_buffer();
    }

    /// An RX FIFO slot the host has finished reading.
    pub fn take_returned_rx(&mut self) -> Option<RxToken> {
        self.reclaim_tx();
        self.returned_rx.pop()
    }

    pub fn publication_available(&mut self) -> bool {
        self.reclaim_tx();
        output_queue_has_capacity(self.state.tx_queued, self.state.tx_reclaimed)
    }

    /// Free firmware-to-host descriptors.
    pub fn spare_publications(&mut self) -> u32 {
        self.reclaim_tx();
        OUTPUT_QUEUE_DEPTH
            .saturating_sub(self.state.tx_queued.wrapping_sub(self.state.tx_reclaimed))
    }

    /// Command replies that could still be published: each needs a
    /// firmware-to-host descriptor and a shared output buffer.
    pub fn spare_responses(&mut self) -> u32 {
        // Reclaim first: it frees shared buffers as well as descriptors.
        self.reclaim_tx();
        let free_slots = self.slots.used.iter().filter(|used| !**used).count() as u32;
        self.spare_publications().min(free_slots)
    }

    pub fn output_available(&mut self) -> bool {
        self.publication_available() && self.slots.used.contains(&false)
    }

    /// Fill a free 384-byte output buffer and publish it: `fill` returns the
    /// length it wrote, or `None` to publish nothing. Whether it published.
    pub fn publish_with(&mut self, fill: impl FnOnce(&mut [u8]) -> Option<usize>) -> bool {
        self.publish_shared(|buffer, _| fill(buffer).filter(|&length| length <= SHARED_BUFFER_SIZE))
    }

    fn detach_rx_buffer(&mut self, consumer: u32) {
        self.state.rx_consumer = consumer.wrapping_add(1);
        drain_write_buffer();
    }

    fn append_request_credit(&mut self, token: RequestReleaseToken) {
        let buffer_address = token.buffer_address as usize;
        if buffer_address == 0 {
            return;
        }
        let Some(bus_address) = packet_ram::packet_dma_bus_address(buffer_address) else {
            return;
        };
        self.queues.rx_released = self.queues.rx_released.wrapping_add(1);
        let producer = self.state.rx_producer;
        let producer_slot = (producer & 31) as usize;
        let producer_descriptor = rx_descriptor(producer);
        self.queues.rx_buffers[producer_slot] = buffer_address as u32;
        producer_descriptor.address().set(bus_address);
        producer_descriptor
            .control()
            .set((RX_BUFFER_SIZE as u32 + 1) & 0x1fff);
        self.state.rx_producer = producer.wrapping_add(1);
    }

    pub fn release_request(&mut self, token: RequestReleaseToken) {
        self.append_request_credit(token);
        drain_write_buffer();
    }

    fn next_request_descriptor_ready(&self) -> bool {
        let consumer = self.state.rx_consumer;
        if consumer == self.state.rx_producer {
            return false;
        }
        let descriptor = rx_descriptor(consumer);
        descriptor.control().get() & 1 == 0
    }

    fn schedule_ready_successor_request(&mut self) {
        // Vendor `hif_rx_process()` handles one request per invocation and
        // reschedules itself when the following descriptor is already ready.
        self.rx_request_pending = self.next_request_descriptor_ready();
    }

    fn recycle_rx_buffer(&mut self, consumer: u32, buffer_address: usize) {
        self.detach_rx_buffer(consumer);
        self.release_request(RequestReleaseToken {
            buffer_address: buffer_address as u32,
        });
        self.schedule_ready_successor_request();
    }

    /// No request waiting, no transfer completion to process, and every
    /// output read by the host and reclaimed.
    pub fn settled(&self) -> bool {
        !self.rx_request_pending
            && !self.tx_completion_pending
            && self.returned_rx.len == 0
            && self.state.tx_queued == self.state.tx_reclaimed
    }

    /// A host request is waiting, whether or not it can be answered yet.
    pub fn request_pending(&self) -> bool {
        self.rx_request_pending
    }

    /// Reports whether an IRQ-notified host-to-firmware request is ready for
    /// one cooperative dispatch invocation.
    pub fn request_available(&self) -> bool {
        self.rx_request_pending && self.next_request_descriptor_ready() && self.response_available()
    }

    /// Whether one command response can be copied into independent output
    /// storage without consuming a request buffer first.
    pub fn response_available(&self) -> bool {
        response_storage_available(
            self.state.tx_queued,
            self.state.tx_reclaimed,
            &self.slots.used,
        )
    }

    pub fn poll_request(&mut self) -> Option<ReceivedRequest> {
        self.reclaim_tx();
        // Every request may need an immediate response. Queue space alone is
        // insufficient: RX output can occupy all shared response buffers.
        // Preserve the pending invocation and descriptor until both are free.
        if !self.rx_request_pending || !self.response_available() {
            return None;
        }
        // Consume exactly one scheduled invocation. A ready successor below
        // schedules the next invocation, matching vendor cooperative dispatch.
        self.rx_request_pending = false;
        let consumer = self.state.rx_consumer;
        if consumer == self.state.rx_producer {
            return None;
        }

        let descriptor = rx_descriptor(consumer);
        let control = descriptor.control().get();
        if control & 1 != 0 {
            return None;
        }

        let slot = (consumer & 31) as usize;
        let buffer_address = self.queues.rx_buffers[slot] as usize;
        let descriptor_len = (control & 0x1ffe) as usize;
        if buffer_address == 0 || descriptor_len < 4 {
            self.recycle_rx_buffer(consumer, buffer_address);
            return None;
        }

        let wire_len = unsafe { (buffer_address as *const u16).read_volatile() as usize };
        let raw_id = unsafe { ((buffer_address + 2) as *const u16).read_volatile() };
        // Host-to-firmware descriptors may contain requests only. Under heavy
        // traffic we have observed a consumed output buffer reappear on this
        // ring with a 0x04xx response header. Never dispatch such a reflected
        // firmware message as a new command: doing so manufactures 0x0400 and
        // fatally desynchronizes cw1200's synchronous command state.
        // Request ID zero is also absent from the XR819 WSM command set. Turn
        // its first occurrence into a terminal transport snapshot instead of
        // manufacturing an unsupported-command 0x0400 response.
        if raw_id & 0x1fff == 0 {
            unsafe {
                let word =
                    |offset: usize| ((buffer_address + offset) as *const u32).read_volatile();
                publish_mac_fatal_exception(&[
                    buffer_address as u32,
                    consumer,
                    self.state.rx_producer,
                    control,
                    wire_len as u32,
                    u32::from(raw_id),
                    word(0),
                    word(4),
                    word(8),
                    word(0x0c),
                    word(0x10),
                    word(0x14),
                    word(0x18),
                    word(0x1c),
                    self.shared.status().get(),
                    tx_producer(),
                    self.state.tx_consumer,
                    self.state.tx_queued,
                ]);
            }
            // Reported above.
            loop {
                core::hint::spin_loop();
            }
        }
        if wire_len < 4 || raw_id & 0x0c00 != 0 {
            self.recycle_rx_buffer(consumer, buffer_address);
            return None;
        }
        let length = wire_len.min(descriptor_len).min(RX_BUFFER_SIZE);
        // CW1200 puts a link ID in bits 6..9. The vendor firmware read bits
        // 6..7 as an interface; the host driver has one, always 0.
        let id = raw_id & 0x0c3f;
        let link_id = ((raw_id >> 6) & 0x0f) as u8;
        let payload_len = length.saturating_sub(4).min(REQUEST_PAYLOAD_CAPACITY);
        // Keep the packet-RAM request buffer borrowed until the dispatcher
        // explicitly releases it. Vendor ordinary TX stores its MPDU pointer
        // directly in the class-0 context and returns this buffer only after
        // the WSM TX confirmation.
        self.detach_rx_buffer(consumer);
        self.schedule_ready_successor_request();

        Some(ReceivedRequest {
            id,
            link_id,
            buffer: RequestBuffer {
                buffer_address: buffer_address as u32,
                payload_length: payload_len as u16,
            },
        })
    }

    /// Appends one complete message to the vendor-shaped 64-entry software
    /// output queue, then fills any free hardware descriptors in FIFO order.
    fn enqueue_output(&mut self, buffer_address: usize, length: u16, backing: OutputBacking) {
        let queued = self.state.tx_queued;
        assert!(output_queue_has_capacity(queued, self.state.tx_reclaimed));
        let queue_slot = (queued & 63) as usize;
        self.queues.tx_buffers[queue_slot] = buffer_address as u32;
        debug_assert_eq!(
            unsafe { (buffer_address as *const u16).read_volatile() },
            length
        );
        self.backing[queue_slot] = Some(backing);
        self.state.tx_queued = queued.wrapping_add(1);
        self.stage_next_tx();
        drain_write_buffer();
    }

    /// Fill a free 384-byte output buffer directly while queuing request buffer
    /// credits without intermediate write-buffer drains; `enqueue_output`
    /// drains once after both the credits and output descriptor are staged.
    pub fn publish_with_deferred_releases(
        &mut self,
        fill: impl FnOnce(&mut [u8], &mut dyn FnMut(RequestReleaseToken)) -> usize,
    ) -> bool {
        self.publish_shared(|buffer, release| Some(fill(buffer, release)))
    }

    fn publish_shared(
        &mut self,
        fill: impl FnOnce(&mut [u8], &mut dyn FnMut(RequestReleaseToken)) -> Option<usize>,
    ) -> bool {
        if !self.publication_available() {
            return false;
        }
        let Some(slot) = self.slots.reserve() else {
            return false;
        };
        let address = slot.address();
        // SAFETY: a free shared buffer: no descriptor references it until it
        // is published below, and the borrow ends with `fill`.
        let buffer =
            unsafe { core::slice::from_raw_parts_mut(address as *mut u8, SHARED_BUFFER_SIZE) };
        let length = {
            let mut release = |token: RequestReleaseToken| {
                self.append_request_credit(token);
            };
            fill(buffer, &mut release)
        };
        let Some(length) = length else {
            self.slots.release(slot);
            return false;
        };
        if length > SHARED_BUFFER_SIZE {
            crate::halt_always!();
        }
        self.enqueue_output(address, length as u16, OutputBacking::Shared(slot));
        true
    }

    /// Publishes a response for the original request while preserving logical
    /// request identity. The bytes use independent output storage because this
    /// direct-ring implementation does not yet reproduce the vendor HIF
    /// transfer scheduler that safely serializes opposite-direction DMA to the
    /// same packet-RAM pointer. The inherited implementation returns request
    /// credit before enqueuing that copied output; changing this ordering is a
    /// separate HIF lifetime correction, not part of DTCM structural migration.
    /// `source[..length]` holds the WSM response or confirmation.
    pub fn publish_request_in_place(
        &mut self,
        token: RequestReleaseToken,
        source: &[u8],
        length: u16,
    ) {
        self.reclaim_tx();
        assert!(self.response_available());
        let slot = self
            .slots
            .reserve()
            .expect("response availability guarantees a shared slot");
        let buffer_address = slot.address();
        let count = usize::from(length)
            .min(source.len())
            .min(SHARED_BUFFER_SIZE);
        // SAFETY: a free shared output buffer of SHARED_BUFFER_SIZE octets,
        // which no descriptor references until it is published below.
        unsafe {
            core::ptr::copy_nonoverlapping(source.as_ptr(), buffer_address as *mut u8, count);
        }
        self.append_request_credit(token);
        self.enqueue_output(buffer_address, count as u16, OutputBacking::Shared(slot));
    }

    /// Publishes a retained packet-DMA RX slot directly. Its token comes back
    /// through [`Self::take_returned_rx`] once the host has read it.
    pub fn publish_radio(&mut self, indication: PendingIndication) {
        self.enqueue_output(
            indication.address as usize,
            indication.length,
            OutputBacking::Radio(indication.release),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_capacity_requires_queue_and_unreserved_shared_storage() {
        assert!(!response_storage_available(1, 0, &[true, true]));
        assert!(!response_storage_available(64, 0, &[false, false]));
        assert!(response_storage_available(1, 0, &[true, false]));
        assert!(response_storage_available(0, u32::MAX, &[false]));
    }

    #[test]
    fn descriptor_ownership_survives_odd_message_lengths() {
        assert_eq!(owned_descriptor_length(20), 21);
        assert_eq!(owned_descriptor_length(21), 23);
        assert_eq!(owned_descriptor_length(1600 + 16), 1617);
        assert_eq!(owned_descriptor_length(21) & 1, 1);
        assert!(owned_descriptor_length(21) & 0x1ffe >= 21);
    }

    #[test]
    fn tx_ring_capacity_handles_counter_wrap() {
        assert!(tx_ring_has_capacity(3, 0));
        assert!(!tx_ring_has_capacity(4, 0));
        assert!(tx_ring_has_capacity(1, u32::MAX));
        assert!(!tx_ring_has_capacity(2, u32::MAX - 1));
    }

    #[test]
    fn software_output_queue_has_vendor_depth_and_wraps() {
        assert!(output_queue_has_capacity(63, 0));
        assert!(!output_queue_has_capacity(64, 0));
        assert!(output_queue_has_capacity(31, u32::MAX - 31));
        assert!(!output_queue_has_capacity(32, u32::MAX - 31));
    }

    #[test]
    fn descriptor_preserves_presequenced_header_control_bits() {
        assert_eq!(descriptor_sequence(0x0413), 0);
        assert_eq!(descriptor_sequence(0x2413), 1);
        assert_eq!(descriptor_sequence(0x4413), 2);
        assert_eq!(descriptor_sequence(0x6413), 3);
        // Callers sample these bits before assigning the new WSM sequence.
    }

    #[test]
    fn host_input_rejects_firmware_response_and_indication_classes() {
        assert_eq!(0x0004_u16 & 0x0c00, 0);
        assert_ne!(0x0400_u16 & 0x0c00, 0);
        assert_ne!(0x0404_u16 & 0x0c00, 0);
        assert_ne!(0x0804_u16 & 0x0c00, 0);
    }
}
