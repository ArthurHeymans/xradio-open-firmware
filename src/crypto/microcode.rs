//! The program the AES engine runs: CCM with AES-128 and an 8-byte MIC, for
//! the command words in [`super::engine`]. The manual's page on the engine's
//! microcode describes the processor and its instructions.
//!
//! Between commands R holds the next counter block, S the CBC-MAC so far and
//! K the key. Each payload block takes two cipher runs, one for the
//! keystream and one for the MAC. A result leaves the cipher when it is
//! ready and is lost if its destination is not selected in time (46 cycles
//! after the start), so code between a start and [`Op::CipherDone`] must stay
//! short. `super::model` checks this on the host.

/// Addresses are nine bits.
const MAX_LEN: usize = 512;
const PAGE: usize = 256;
/// Entry points: key, context, block, end of transfer and two never seen to
/// run.
const ENTRIES: [Label; 6] = [
    Label::Key,
    Label::Context,
    Label::Block,
    Label::Finish,
    Label::Stop,
    Label::Stop,
];

// Registers, for `Op::Clock`.
const R: u8 = 1;
const W: u8 = 1 << 1;
const K: u8 = 1 << 2;
const S: u8 = 1 << 3;

/// Operand A of the X bus.
#[derive(Clone, Copy)]
enum A {
    Zero = 0,
    In = 1,
    R = 2,
}

/// Operand B, which the X and Y buses share.
#[derive(Clone, Copy)]
enum B {
    Zero = 0,
    In = 1,
    /// The bank `Op::Bank` selected.
    Bank = 2,
}

/// The registers that can be operand B.
#[derive(Clone, Copy)]
enum Reg {
    W = 0,
    S = 4,
}

/// What a register shifts in.
#[derive(Clone, Copy)]
enum Load {
    X,
    Y,
    /// Its own value (for the unselected bank, the selected bank's).
    Hold,
}

#[derive(Clone, Copy)]
enum Fifo {
    Off = 0,
    Out = 1,
    In = 2,
    InOut = 3,
}

#[derive(Clone, Copy)]
enum Label {
    Stop,
    Pass,
    Encrypt,
    Result,
    Align,
    Rotate,
    Compare,
    Reset,
    Key,
    Context,
    Block,
    Data,
    Whole,
    Open,
    Next,
    Finish,
    FinishOpen,
    Last,
    SealDone,
    LastOpen,
    AllData,
    ShortTag,
    OpenTag,
    Count,
}

#[derive(Clone, Copy)]
enum Op {
    /// Defines a label; no code.
    At(Label),
    /// Pads to the second page.
    Page,
    Nop,
    /// Sleep until the next command or block.
    Wait,
    Call(Label),
    Return,
    IfZero(Label),
    IfNotZero(Label),

    /// X = A xor B, and Y = B. One instruction for both buses because they
    /// share B.
    Bus(A, B),
    /// X = A xor B, and Y = B xor the cipher's result.
    BusCipher(A, B),
    /// What R loads.
    LoadR(Load),
    /// Select W or S as the bank, and what both load. The output FIFO takes
    /// Y for `Load::Y`, X otherwise.
    Bank(Reg, Load),
    /// The registers that shift during streams.
    Clock(u8),
    Fifo(Fifo),
    /// Move four words.
    Stream,
    StreamDone,
    StartCipher,
    CipherDone,
    /// Streams load the key, or no longer do.
    LoadKey(bool),
    /// Add 1 to R. Only while the cipher is idle.
    Increment,

    // The selected bank's shifter, for the next stream.
    NoShift,
    RotateByte,
    /// `RotateByte` shifts in the constant byte, or what it shifts out.
    ShiftInConstant(bool),
    /// Rotate left by the bytes in `SetRotation`.
    RotateBytes,
    RotateDone,

    // The four-bit accumulator.
    Set(u8),
    And(u8),
    Or(u8),
    /// 2 becomes 1.
    RotateRight,
    /// Bit 0: encrypt. Bit 1: associated data. Bit 3: last block.
    Command,
    Status,
    /// Bytes in this block, 0 for 16.
    Length,
    /// Bit 1: X was zero throughout the last stream.
    Flags,
    Counter,
    SetCounter,
    AndCounter,
    SubtractFromCounter,
    /// Status bits 3:0. Bit 0 is the MIC check, bit 3 asks for `Finish`.
    SetStatus,
    /// The next transfer replaces this many last bytes, by what `SetFill`
    /// says.
    SetTail,
    /// What the replaced bytes are, whatever the buses carry: 0 for zero.
    /// 1 for R if A is zero or IN, and IN if A is R. 2 for the bank if B is
    /// zero or IN, and IN if B is the bank.
    SetFill,
    SetRotation,
    /// Shift four bits into the constant byte.
    SetConstant,
    SetCipher,
}

use Op::*;

#[rustfmt::skip]
const SOURCE: &[Op] = &[
    At(Label::Stop), Wait,

    // Subroutines.
    At(Label::Pass), Stream, StreamDone, Return,
    // The cipher reads X in the four cycles from the fifth after its start.
    At(Label::Encrypt), StartCipher, Nop, Nop, Nop, Nop, Nop, Nop, Return,
    At(Label::Result), CipherDone, Return,
    // R = W rotated left by CNT bytes.
    At(Label::Align),
        Bank(Reg::W, Load::Hold), Clock(W), Counter, SetRotation, RotateBytes, RotateDone,
        Bus(A::Zero, B::Bank), LoadR(Load::X), Clock(R | W),
        Stream, StreamDone, NoShift, Return,
    At(Label::Rotate), RotateBytes, RotateDone, Return,
    // ACC = 2 if R is zero up to the tail.
    At(Label::Compare),
        Bus(A::R, B::Zero), LoadR(Load::Hold), Clock(R), Stream, StreamDone,
        Set(0), SetTail, Flags, And(2), Return,
    // Also clears the last frame's MIC check: the engine reports an empty
    // payload as done without running this program.
    At(Label::Reset),
        Fifo(Fifo::Off), ShiftInConstant(false), NoShift,
        Set(0), SetTail, SetFill, SetStatus, Return,

    At(Label::Key),
        Call(Label::Reset), SetCipher,
        // K loads X or Y as the output does, and only X has the key.
        Bus(A::In, B::Zero), Bank(Reg::W, Load::X), Clock(K),
        Fifo(Fifo::In), LoadKey(true), Call(Label::Pass),
        Fifo(Fifo::Off), LoadKey(false), Wait,

    // The context is 01, the nonce and the payload length. The counter block
    // is the same with counter 1 for the length, the first MAC block the
    // same with 59 for the 01.
    At(Label::Context),
        Call(Label::Reset),
        Bus(A::In, B::Zero), LoadR(Load::X), Bank(Reg::W, Load::X), Clock(R | W),
        Fifo(Fifo::In), Call(Label::Pass), Fifo(Fifo::Off),
        Set(2), SetTail, Bus(A::R, B::Zero), Clock(R), Call(Label::Pass),
        Set(0), SetTail, Increment,
        // W: rotate the 59 in at the end, then around to the front.
        Set(5), SetConstant, Set(9), SetConstant,
        ShiftInConstant(true), RotateByte, Bank(Reg::W, Load::Hold), Clock(W), Call(Label::Pass),
        ShiftInConstant(false), Set(15), SetRotation, Call(Label::Rotate),
        Bus(A::Zero, B::Bank), Clock(W | K), Call(Label::Encrypt), NoShift,
        BusCipher(A::Zero, B::Zero), Bank(Reg::S, Load::Y), Clock(S), CipherDone, Wait,

    At(Label::Block),
        Command, And(2), IfZero(Label::Data), Nop,
        // Associated data, already padded.
        Bus(A::In, B::Bank), Bank(Reg::S, Load::X), Clock(S),
        Fifo(Fifo::In), Call(Label::Pass), Fifo(Fifo::Off), Nop, Nop,
        Bus(A::Zero, B::Bank), Bank(Reg::S, Load::Hold), Clock(S | K), Call(Label::Encrypt),
        BusCipher(A::Zero, B::Zero), Bank(Reg::S, Load::Y), Clock(S), CipherDone, Wait,

    // W = counter, R = MAC while the keystream is computed.
    At(Label::Data),
        Bus(A::R, B::Zero), LoadR(Load::Hold), Bank(Reg::W, Load::X), Clock(R | W | K),
        Call(Label::Encrypt),
        Bus(A::Zero, B::Bank), Bank(Reg::S, Load::Hold), LoadR(Load::X), Clock(R | S),
        Call(Label::Pass),
        Command, And(8), IfZero(Label::Whole), Nop, Call(Label::Last),
    At(Label::Whole),
        Command, And(1), IfZero(Label::Open), Nop,
        // Out: IN ^ keystream. R = MAC ^ IN.
        BusCipher(A::R, B::In), Bank(Reg::W, Load::Y), LoadR(Load::X), Clock(R),
        Fifo(Fifo::InOut), Call(Label::Result), Fifo(Fifo::Off),
        Bus(A::R, B::Zero), LoadR(Load::Hold), Clock(R | K), Call(Label::Encrypt),
        Command, And(1), IfNotZero(Label::Next), Nop,
    At(Label::Open),
        // Out and S: IN ^ keystream.
        BusCipher(A::Zero, B::In), Bank(Reg::W, Load::Y), Clock(S),
        Fifo(Fifo::InOut), Call(Label::Result), Fifo(Fifo::Off),
        Bus(A::R, B::Bank), LoadR(Load::Hold), Bank(Reg::S, Load::Hold), Clock(R | S | K),
        Call(Label::Encrypt),
    At(Label::Next),
        Bus(A::Zero, B::Bank), Bank(Reg::W, Load::Hold), LoadR(Load::X), Clock(R | W),
        Call(Label::Pass),
        BusCipher(A::Zero, B::Zero), Bank(Reg::S, Load::Y), Clock(S), Call(Label::Result),
        Increment, Wait,

    // What of the MIC did not fit beside the last block.
    At(Label::Finish),
        Command, And(1), IfZero(Label::FinishOpen), Nop,
        Bus(A::R, B::Zero), LoadR(Load::Hold), Clock(R), Counter, Or(8), SetTail,
        Fifo(Fifo::Out), Call(Label::Pass), Fifo(Fifo::Off), Set(0), SetTail, SetStatus, Wait,
    At(Label::FinishOpen), Call(Label::OpenTag),

    Page,
    // The last block has n = 1 to 16 bytes. CNT = -n modulo 16. W = counter,
    // R and S = MAC, and the keystream is on its way.
    At(Label::Last),
        Set(0), SetCounter, Length, SubtractFromCounter, Counter, SetTail,
        Command, And(1), IfZero(Label::LastOpen), Nop,
        // S = ciphertext, R = MAC ^ plaintext with the MAC's own tail.
        Set(2), SetFill,
        BusCipher(A::R, B::In), Bank(Reg::S, Load::Y), LoadR(Load::X), Clock(R | S),
        Fifo(Fifo::In), Call(Label::Result), Fifo(Fifo::Off), Set(0), SetTail, SetFill,
        Bus(A::R, B::Zero), LoadR(Load::Hold), Clock(R | K), Call(Label::Encrypt),
        BusCipher(A::Zero, B::Zero), LoadR(Load::Y), Clock(R), Call(Label::Result),
        // W = MIC: the MAC ^ the keystream of counter 0.
        Bus(A::Zero, B::Bank), Bank(Reg::W, Load::Hold), Clock(W | K),
        Set(2), SetTail, Call(Label::Encrypt), Set(0), SetTail,
        Bus(A::R, B::Zero), Bank(Reg::W, Load::X), LoadR(Load::Hold), Clock(R | W),
        Call(Label::Pass),
        BusCipher(A::Zero, B::Bank), Bank(Reg::W, Load::Y), Clock(W), Call(Label::Result),
        // Out: the ciphertext, then as much of the MIC as fits.
        Call(Label::Align),
        Bus(A::Zero, B::Bank), Bank(Reg::S, Load::Hold), LoadR(Load::Hold), Clock(R | S),
        Set(1), SetFill, Counter, SetTail,
        Fifo(Fifo::Out), Call(Label::Pass), Fifo(Fifo::Off), Set(0), SetTail, SetFill,
        Counter, And(8), IfNotZero(Label::SealDone), Nop, Set(8), SetStatus, Wait,
    At(Label::SealDone), Set(0), SetStatus, Wait,

    // S = keystream without its tail, then plaintext and the MIC's start.
    At(Label::LastOpen),
        BusCipher(A::Zero, B::Zero), Bank(Reg::S, Load::Y), Clock(S), Call(Label::Result),
        Set(0), SetTail,
        Bus(A::In, B::Bank), Bank(Reg::S, Load::X), Fifo(Fifo::In), Call(Label::Pass),
        Fifo(Fifo::Off),
        // W = the keystream of counter 0 ^ S, rotated so the MIC comes first.
        Bus(A::Zero, B::Bank), Bank(Reg::W, Load::Hold), Clock(W | K),
        Set(2), SetTail, Length, SetRotation, Call(Label::Encrypt), Set(0), SetTail,
        Bus(A::Zero, B::Bank), Bank(Reg::S, Load::X), Clock(W | S), Call(Label::Pass),
        Bank(Reg::W, Load::Hold), Clock(W), Call(Label::Rotate),
        BusCipher(A::Zero, B::Bank), Bank(Reg::W, Load::Y), Call(Label::Result), NoShift,
        // Out and S: the plaintext alone.
        Bus(A::Zero, B::Bank), Bank(Reg::S, Load::X), Clock(S), Counter, SetTail,
        Fifo(Fifo::Out), Call(Label::Pass), Fifo(Fifo::Off), Set(0), SetTail,
        Bus(A::R, B::Bank), LoadR(Load::Hold), Bank(Reg::S, Load::Hold), Clock(R | S | K),
        Call(Label::Encrypt),
        BusCipher(A::Zero, B::Zero), LoadR(Load::Y), Clock(R), Call(Label::Result),
        // R = MAC ^ W: zero where the received MIC is right.
        Bus(A::R, B::Bank), Bank(Reg::W, Load::Hold), LoadR(Load::X), Clock(R | W),
        Call(Label::Pass),
        Counter, And(8), IfNotZero(Label::ShortTag), Nop,
        Length, IfZero(Label::AllData), Nop,
        SetTail, Call(Label::Compare), Or(8), SetStatus, Wait,
    // None of the MIC yet: nothing wrong so far.
    At(Label::AllData), Set(10), SetStatus, Wait,
    At(Label::ShortTag),
        Set(8), SetTail, Call(Label::Compare), RotateRight, SetStatus, Wait,

    // The rest of the MIC. R's end is the MAC ^ keystream ^ plaintext, so
    // aligning it and adding the plaintext gives the expected bytes.
    At(Label::OpenTag),
        Bus(A::R, B::Zero), Bank(Reg::W, Load::X), LoadR(Load::Hold), Clock(R | W),
        Call(Label::Pass), Call(Label::Align),
        Bus(A::R, B::Bank), Bank(Reg::S, Load::Hold), LoadR(Load::X), Clock(R | S),
        Call(Label::Pass),
        // An unaligned destination gets its last bytes only when another word
        // follows the plaintext, so push some. The transfer's length keeps
        // them out of memory.
        Bus(A::R, B::In), LoadR(Load::Hold), Clock(R), Counter, Or(8), SetTail,
        Fifo(Fifo::InOut), Call(Label::Pass), Fifo(Fifo::Off), Set(0), SetTail,
        // Both parts must match.
        Status, And(2), SetCounter, Flags, And(2), AndCounter, Counter, RotateRight,
        SetStatus, Wait,
];

impl Op {
    /// The instruction's bytes, without a label's address, and their number.
    const fn encode(self) -> ([u8; 2], usize) {
        const fn nibble(high: u8, low: u8) -> ([u8; 2], usize) {
            assert!(low < 16);
            ([high << 4 | low, 0], 1)
        }
        match self {
            At(_) | Page => ([0; 2], 0),
            Nop => ([0x00, 0], 1),
            Wait => ([0x01, 0], 1),
            Call(_) => ([0x02, 0], 2),
            IfZero(_) => ([0x04, 0], 2),
            IfNotZero(_) => ([0x05, 0], 2),
            Return => ([0x09, 0], 1),
            CipherDone => ([0x0b, 0], 1),
            StreamDone => ([0x0c, 0], 1),
            RotateDone => ([0x0e, 0], 1),
            Stream => ([0x14, 0], 1),
            Increment => ([0x19, 0], 1),
            StartCipher => ([0x1b, 0], 1),
            RotateBytes => ([0x1f, 0], 1),
            Clock(registers) => nibble(2, registers),
            Fifo(fifo) => nibble(3, 4 | fifo as u8),
            ShiftInConstant(constant) => nibble(3, 8 | constant as u8),
            NoShift => ([0x3c, 0], 1),
            RotateByte => ([0x3d, 0], 1),
            // Y before X: either selects B, and both select the same.
            Bus(a, b) => ([0x50 | (b as u8) << 2, 0x40 | (b as u8) << 2 | a as u8], 2),
            BusCipher(a, b) => ([0x51 | (b as u8) << 2, 0x40 | (b as u8) << 2 | a as u8], 2),
            LoadR(load) => nibble(
                6,
                match load {
                    Load::X => 0,
                    Load::Y => 1,
                    Load::Hold => 2,
                },
            ),
            Bank(bank, load) => nibble(
                6,
                8 | bank as u8
                    | match load {
                        Load::X => 0,
                        Load::Y => 1,
                        Load::Hold => 2,
                    },
            ),
            LoadKey(load) => nibble(7, if load { 0xe } else { 0xc }),
            Command => ([0xa0, 0], 1),
            Status => ([0xa1, 0], 1),
            Length => ([0xa2, 0], 1),
            Flags => ([0xa4, 0], 1),
            RotateRight => ([0xa7, 0], 1),
            Counter => ([0xa8, 0], 1),
            SetStatus => ([0xad, 0], 1),
            SetTail => ([0xae, 0], 1),
            SetRotation => ([0xaf, 0], 1),
            SetCounter => ([0xb4, 0], 1),
            AndCounter => ([0xb5, 0], 1),
            SubtractFromCounter => ([0xb9, 0], 1),
            SetConstant => ([0xbc, 0], 1),
            SetCipher => ([0xbd, 0], 1),
            SetFill => ([0xbe, 0], 1),
            Set(value) => nibble(0xc, value),
            And(value) => nibble(0xd, value),
            Or(value) => nibble(0xe, value),
        }
    }
}

struct Layout {
    labels: [usize; Label::Count as usize],
    len: usize,
}

const LAYOUT: Layout = {
    let mut labels = [usize::MAX; Label::Count as usize];
    let mut len = ENTRIES.len();
    let mut index = 0;
    while index < SOURCE.len() {
        match SOURCE[index] {
            At(label) => {
                assert!(labels[label as usize] == usize::MAX, "label defined twice");
                labels[label as usize] = len;
            }
            Page => {
                assert!(len <= PAGE, "the first page is full");
                len = PAGE;
            }
            op => len += op.encode().1,
        }
        index += 1;
    }
    assert!(len <= MAX_LEN, "the program is too long");
    Layout { labels, len }
};

const fn address(label: Label) -> usize {
    let address = LAYOUT.labels[label as usize];
    // An undefined label is `usize::MAX`.
    assert!(address < LAYOUT.len, "no code at the label");
    address
}

/// The bytes to upload.
pub(super) const PROGRAM: [u8; LAYOUT.len] = {
    let mut program = [0; LAYOUT.len];
    let mut at = 0;
    while at < ENTRIES.len() {
        let entry = address(ENTRIES[at]);
        assert!(entry < PAGE, "entry points are in the first page");
        program[at] = entry as u8;
        at += 1;
    }
    let mut index = 0;
    while index < SOURCE.len() {
        let op = SOURCE[index];
        let (mut bytes, len) = op.encode();
        match op {
            Page => at = PAGE,
            Call(label) => {
                let target = address(label);
                bytes = [bytes[0] | (target / PAGE) as u8, (target % PAGE) as u8];
            }
            IfZero(label) | IfNotZero(label) => {
                let target = address(label);
                assert!(target / PAGE == (at + 1) / PAGE, "branch leaves its page");
                bytes[1] = (target % PAGE) as u8;
            }
            _ => {}
        }
        let mut byte = 0;
        while byte < len {
            program[at] = bytes[byte];
            at += 1;
            byte += 1;
        }
        index += 1;
    }
    assert!(at == LAYOUT.len);
    program
};
