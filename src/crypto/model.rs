//! A model of the AES engine's microcode processor, to run [`PROGRAM`]
//! against RustCrypto on the host. Tests only.
//!
//! It executes the assembled bytes one cycle at a time, with the timing
//! measured on the chip. What has not been measured is an error, not a guess.
//! It covers the instructions the program uses, not the DMA's alignment, the
//! engine's registers or its timeouts.
//!
//! The model itself was checked against the chip with programs that had one
//! random byte changed: of about 21,000 results it gave, the chip differed in
//! 8. `model_vectors.txt` keeps a sample. The self-test at startup still
//! decides whether the real engine works.

use super::engine::hardware_aad_tail_command;
use super::microcode::PROGRAM;
use aes::cipher::{BlockEncrypt, KeyInit};
use std::{collections::VecDeque, format, string::String, vec, vec::Vec};

type Word = [u8; 4];

/// Cycles from the cipher's start to the first word it reads and the first
/// word of its result. Words follow each other in successive cycles.
const CIPHER_READS: u32 = 5;
const CIPHER_RESULT: u32 = 47;
/// R is left alone this long after an increment. How long it needs is not
/// known; less than this failed.
const INCREMENT: u32 = 8;
/// More than any entry point needs.
const MAX_CYCLES: u32 = 2000;

fn xor(a: Word, b: Word) -> Word {
    core::array::from_fn(|i| a[i] ^ b[i])
}

/// What moves words between the registers.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Transfer {
    Stream,
    CipherRead,
    CipherResult,
}

/// What starts the program.
#[derive(Clone, Copy)]
enum Event {
    Key,
    Context,
    /// A block of associated data, and the low bits of its command.
    Aad(u8),
    /// A block of a DMA transfer, and the bytes in it.
    Payload(u8, usize),
    /// After the last block, for the rest of the MIC.
    Finish(u8),
}

/// The selected bank's shifter.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Shifter {
    #[default]
    Off,
    /// `RotateByte`, with the bank it was set for.
    Byte { bank: u8 },
    /// `RotateBytes`, until `NoShift`.
    Bytes,
}

/// Operand B, which X and Y share.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum B {
    #[default]
    Zero,
    In,
    Bank,
}

/// The settings that instructions change and transfers use.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Controls {
    clock: u8,
    /// Operand A: 0 for nothing, 1 for IN, 2 for R.
    a: u8,
    b: B,
    /// Whether Y takes the cipher's result.
    cipher: bool,
    r: u8,
    bank: u8,
    fifo: u8,
    load_key: bool,
    shifter: Shifter,
    shift_in: u8,
    tail: u8,
    fill: u8,
}

struct Model<'a> {
    program: &'a [u8],
    controls: Controls,
    r: [Word; 4],
    w: [Word; 4],
    s: [Word; 4],
    key: [Word; 4],
    acc: u8,
    cnt: u8,
    zero: bool,
    status: u8,
    rotation: u8,
    constant: u8,
    x_was_zero: bool,
    event: Event,

    cycle: u32,
    transfer: Option<(Transfer, u32)>,
    /// Whether a stream has gone through the shifter since it was set.
    shifter_used: bool,
    /// The bank's first byte, which a rotation brings around to the end.
    wrap: u8,
    /// When the cipher started and what it has read.
    cipher: Option<(u32, [Word; 4])>,
    result: [Word; 4],
    rotated_at: u32,
    moved_at: u32,
    incremented_at: u32,

    input: VecDeque<Word>,
    /// `None` for the zeros of a tail, which may or may not reach memory.
    output: Vec<Option<u8>>,
    /// Words taken from the input and pushed to the output in this event.
    taken: u32,
    given: u32,
}

impl B {
    fn decode(op: u8) -> Self {
        match op >> 2 & 3 {
            0 => Self::Zero,
            1 => Self::In,
            _ => Self::Bank,
        }
    }
}

impl<'a> Model<'a> {
    fn new(program: &'a [u8]) -> Self {
        Self {
            program,
            controls: Controls::default(),
            // Nothing may depend on what the registers held before.
            r: [[0xa5; 4]; 4],
            w: [[0x5a; 4]; 4],
            s: [[0xc3; 4]; 4],
            key: [[0x3c; 4]; 4],
            acc: 0xf,
            cnt: 0xf,
            zero: false,
            status: 0xf,
            rotation: 0xf,
            constant: 0xff,
            x_was_zero: false,
            event: Event::Key,
            cycle: 0,
            transfer: None,
            shifter_used: false,
            wrap: 0,
            cipher: None,
            result: [[0; 4]; 4],
            rotated_at: 0,
            moved_at: 0,
            incremented_at: 0,
            input: VecDeque::new(),
            output: Vec::new(),
            taken: 0,
            given: 0,
        }
    }

    fn fault<T>(&self, pc: usize, what: &str) -> Result<T, String> {
        Err(format!("{what} at {pc:#05x}, cycle {}", self.cycle))
    }

    /// Run the program for `event`, until it waits.
    fn run(&mut self, event: Event) -> Result<(), String> {
        self.event = event;
        self.cycle = 0;
        self.rotated_at = 0;
        self.moved_at = 0;
        self.incremented_at = 0;
        self.taken = 0;
        self.given = 0;
        let entry = match event {
            Event::Key => 0,
            Event::Context => 1,
            Event::Aad(_) | Event::Payload(..) => 2,
            Event::Finish(_) => 3,
        };
        let mut pc = usize::from(self.program[entry]);
        let mut return_to = None;
        loop {
            let Some(&op) = self.program.get(pc) else {
                return self.fault(pc, "ran off the program");
            };
            let at = pc;
            pc += 1;
            if self.cycle < self.rotated_at && !matches!(op, 0x00 | 0x0e) {
                return self.fault(at, "goes on during a rotation, not measured");
            }
            let mut cycles = 1;
            let before = self.controls;
            match op {
                0x00 => {}
                0x01 => {
                    if self.transfer.is_some() || self.cipher.is_some() {
                        return self.fault(at, "waits for an event with work in progress");
                    }
                    if self.controls.tail != 0 {
                        return self.fault(at, "waits with a tail set, not measured");
                    }
                    // The DMA moves one block for each event. Sealing has no
                    // input left at the end.
                    let input = match event {
                        Event::Finish(command) if command & 1 != 0 => 0,
                        _ => 4,
                    };
                    if self.taken != input {
                        return self.fault(at, "does not take the input there is");
                    }
                    // Without output at the end, the last bytes for an
                    // unaligned destination stay in the engine.
                    let output = match event {
                        Event::Payload(..) | Event::Finish(_) => 4,
                        _ => 0,
                    };
                    if self.given != output {
                        return self.fault(at, "does not give the output the DMA takes");
                    }
                    return Ok(());
                }
                0x02 | 0x03 => {
                    // Whether the chip remembers an outer call is not known,
                    // so only the last one can return.
                    return_to = Some(at + 2);
                    pc = usize::from(op & 1) << 8 | self.target(at)?;
                    cycles = 2;
                }
                0x04 | 0x05 => {
                    let target = pc & 0x100 | self.target(at)?;
                    pc += 1;
                    if self.zero == (op == 0x04) {
                        pc = target;
                        cycles = 2;
                    }
                }
                0x09 => match return_to.take() {
                    Some(address) => pc = address,
                    None => return self.fault(at, "return without a call"),
                },
                0x0b => {
                    if self.cipher.is_none() {
                        return self.fault(at, "waits for a cipher that is not running");
                    }
                    while self.cipher.is_some() {
                        self.step(at)?;
                    }
                    cycles = 3;
                }
                0x0c => {
                    while matches!(self.transfer, Some((Transfer::Stream, _))) {
                        self.step(at)?;
                    }
                    cycles = 3;
                }
                0x0e => cycles = self.rotated_at.saturating_sub(self.cycle).max(1),
                0x14 => {
                    if self.transfer.is_some() {
                        return self.fault(at, "starts a stream during a transfer");
                    }
                    self.begin(Transfer::Stream);
                }
                0x19 => {
                    if self.cipher.is_some()
                        || self.transfer.is_some()
                        || self.cycle < self.incremented_at
                    {
                        return self.fault(at, "increments R while it is in use");
                    }
                    self.r[3] = u32::from_be_bytes(self.r[3]).wrapping_add(1).to_be_bytes();
                    self.incremented_at = self.cycle + INCREMENT;
                }
                0x1b => {
                    if self.cipher.is_some() || self.transfer.is_some() {
                        return self.fault(at, "starts the cipher while it is in use");
                    }
                    self.cipher = Some((self.cycle, [[0; 4]; 4]));
                }
                0x1f => {
                    let bank = self.controls.bank;
                    let clocked = if bank & 4 == 0 { 2 } else { 8 };
                    if self.cycle < self.moved_at + 3
                        || matches!(self.controls.shifter, Shifter::Byte { .. })
                            && !self.shifter_used
                        || self.controls.clock & clocked == 0
                        || bank & 2 == 0
                    {
                        return self.fault(at, "rotates a bank that is not ready for it");
                    }
                    let count = usize::from(self.rotation);
                    self.bank().as_flattened_mut().rotate_left(count);
                    let words = (count as u32 / 4).max(1);
                    self.rotated_at = self.cycle + 1 + words + [0, 5, 10, 5][count % 4];
                    self.controls.shifter = Shifter::Bytes;
                }
                0x20..=0x2f => self.controls.clock = op & 0xf,
                0x34..=0x37 => self.controls.fifo = op & 3,
                0x38 | 0x39 => self.controls.shift_in = op & 1,
                0x3c => self.controls.shifter = Shifter::Off,
                0x3d => {
                    let bank = self.controls.bank & 4;
                    self.controls.shifter = Shifter::Byte { bank };
                    self.shifter_used = false;
                }
                0x40..=0x4b if op & 3 != 3 => {
                    self.controls.a = op & 3;
                    self.controls.b = B::decode(op);
                }
                0x50..=0x5b if op & 2 == 0 => {
                    self.controls.cipher = op & 1 != 0;
                    self.controls.b = B::decode(op);
                }
                0x60..=0x62 => self.controls.r = op & 3,
                0x68..=0x6f => self.controls.bank = op & 7,
                0x7c | 0x7e => self.controls.load_key = op == 0x7e,
                0xa0 => match event {
                    Event::Aad(command) | Event::Payload(command, _) | Event::Finish(command) => {
                        self.set_acc(command);
                    }
                    _ => return self.fault(at, "reads a command that was not measured"),
                },
                0xa1 => self.set_acc(self.status),
                0xa2 => match event {
                    Event::Payload(_, length) => self.set_acc((length % 16) as u8),
                    // The length stays that of the last block.
                    Event::Finish(_) => return self.fault(at, "length at the end, not measured"),
                    _ => return self.fault(at, "length without a payload, not measured"),
                },
                // The other flags are not modelled, so programs must mask them.
                0xa4 => {
                    if self.program.get(pc) != Some(&0xd2) {
                        return self.fault(at, "uses flags that are not modelled");
                    }
                    self.set_acc(u8::from(self.x_was_zero) << 1);
                }
                0xa7 => self.set_acc(self.acc >> 1 | self.acc << 3),
                0xa8 => self.set_acc(self.cnt),
                0xad => self.status = self.acc,
                0xae => {
                    if self.transfer.is_some() || self.cipher_reads() {
                        return self.fault(at, "sets the tail during a transfer, not measured");
                    }
                    self.controls.tail = self.acc;
                }
                0xaf => self.rotation = self.acc,
                0xb4 => self.set_cnt(self.acc),
                0xb5 => self.set_cnt(self.cnt & self.acc),
                0xb9 => self.set_cnt(self.cnt.wrapping_sub(self.acc)),
                0xbc => self.constant = self.constant << 4 | self.acc,
                0xbd if self.acc == 0 => {}
                0xbe if self.acc < 4 => self.controls.fill = self.acc,
                0xc0..=0xcf => self.set_acc(op & 0xf),
                0xd0..=0xdf => self.set_acc(self.acc & op),
                0xe0..=0xef => self.set_acc(self.acc | op),
                _ => return self.fault(at, &format!("instruction {op:02x} is not modelled")),
            }
            // A transfer sees an instruction's effect in the next cycle.
            let waited = matches!(op, 0x0b | 0x0c);
            let before = if waited { self.controls } else { before };
            let mut after = core::mem::replace(&mut self.controls, before);
            self.step(at)?;
            if op != 0xae {
                after.tail = self.controls.tail;
            }
            let fixed = |c: Controls| (c.fifo, c.shifter, c.shift_in, c.load_key, c.fill);
            if self.transfer.is_some() && fixed(before) != fixed(after) {
                return self.fault(at, "changes a setting during a transfer, not measured");
            }
            self.controls = after;
            for _ in 1..cycles {
                self.step(at)?;
            }
            if self.cycle > MAX_CYCLES {
                return self.fault(at, "does not finish");
            }
        }
    }

    /// The low byte of a call's or branch's target.
    fn target(&self, at: usize) -> Result<usize, String> {
        match self.program.get(at + 1) {
            Some(&target) => Ok(usize::from(target)),
            None => self.fault(at, "ran off the program"),
        }
    }

    fn set_acc(&mut self, value: u8) {
        self.acc = value & 0xf;
        self.zero = self.acc == 0;
    }

    fn set_cnt(&mut self, value: u8) {
        self.cnt = value & 0xf;
        self.zero = self.cnt == 0;
    }

    fn bank(&mut self) -> &mut [Word; 4] {
        if self.controls.bank & 4 == 0 {
            &mut self.w
        } else {
            &mut self.s
        }
    }

    /// Whether the cipher has started and not yet read its block.
    fn cipher_reads(&self) -> bool {
        self.cipher
            .is_some_and(|(started, _)| self.cycle <= started + CIPHER_READS + 3)
    }

    fn begin(&mut self, transfer: Transfer) {
        self.wrap = self.bank()[0][0];
        self.transfer = Some((transfer, 0));
    }

    /// One cycle of the data path.
    fn step(&mut self, pc: usize) -> Result<(), String> {
        if let Some((started, _)) = self.cipher {
            let elapsed = self.cycle - started;
            if elapsed == CIPHER_READS || elapsed == CIPHER_RESULT {
                if self.transfer.is_some() {
                    return self.fault(pc, "the cipher needs the buses during a stream");
                }
                self.begin(if elapsed == CIPHER_READS {
                    Transfer::CipherRead
                } else {
                    Transfer::CipherResult
                });
            }
        }
        if let Some((transfer, index)) = self.transfer {
            if self.cycle < self.rotated_at {
                return self.fault(pc, "moves words during a rotation, not measured");
            }
            self.move_word(pc, transfer, index)?;
            self.moved_at = self.cycle;
            self.transfer = (index < 3).then_some((transfer, index + 1));
            if self.transfer.is_none() {
                // The tail counts for one transfer.
                self.controls.tail = 0;
                match transfer {
                    Transfer::CipherRead => {
                        let (_, block) = self.cipher.unwrap();
                        let key = aes::Aes128::new_from_slice(self.key.as_flattened()).unwrap();
                        let mut block = aes::Block::clone_from_slice(block.as_flattened());
                        key.encrypt_block(&mut block);
                        self.result.as_flattened_mut().copy_from_slice(&block);
                    }
                    Transfer::CipherResult => self.cipher = None,
                    Transfer::Stream => {}
                }
            }
        }
        self.cycle += 1;
        Ok(())
    }

    fn move_word(&mut self, pc: usize, transfer: Transfer, index: u32) -> Result<(), String> {
        let c = self.controls;
        let cipher = transfer == Transfer::CipherResult;
        if let Shifter::Byte { bank } = c.shifter
            && (c.b == B::Bank || c.bank & 4 != bank)
        {
            return self.fault(pc, "uses a bank while its shifter is on, not measured");
        }
        if c.cipher && transfer == Transfer::Stream {
            return self.fault(pc, "streams the cipher's result while it has none");
        }
        if c.load_key && transfer != Transfer::Stream {
            return self.fault(pc, "loads the key during a cipher run, not measured");
        }
        if c.clock & 1 != 0 && self.cycle < self.incremented_at {
            return self.fault(pc, "moves R right after an increment");
        }
        let bank = self.bank()[0];
        let next = self.bank()[1][0];
        let input = if c.fifo & 2 != 0 {
            if transfer == Transfer::CipherRead {
                return self.fault(pc, "the cipher reads from the input, not measured");
            }
            self.taken += 1;
            match self.input.pop_front() {
                Some(word) => Some(word),
                None => return self.fault(pc, "the input is empty"),
            }
        } else {
            None
        };
        let need_input = || input.ok_or(format!("IN without input at {pc:#05x}"));

        // Operands, and what takes their place in the tail.
        let a = match c.a {
            0 => [0; 4],
            1 => need_input()?,
            _ => self.r[0],
        };
        let b = match c.b {
            B::Zero => [0; 4],
            B::In => need_input()?,
            B::Bank => bank,
        };
        let mut x = xor(a, b);
        let mut y = b;
        if cipher && c.cipher {
            y = xor(y, self.result[index as usize]);
        }
        let end = 16 - usize::from(c.tail);
        for byte in 0..4 {
            if index as usize * 4 + byte < end {
                continue;
            }
            let a = match (c.fill & 1, c.a) {
                (0, _) => 0,
                (_, 2) => need_input()?[byte],
                _ => self.r[0][byte],
            };
            let b = match (c.fill & 2, c.b) {
                (0, _) => 0,
                (_, B::Bank) => need_input()?[byte],
                _ => bank[byte],
            };
            x[byte] = a ^ b;
            y[byte] = b;
        }

        self.shifter_used = true;
        if index == 0 {
            self.x_was_zero = true;
        }
        self.x_was_zero &= x == [0; 4];
        if transfer == Transfer::CipherRead {
            self.cipher.as_mut().unwrap().1[index as usize] = x;
        }
        let z = if c.bank & 1 == 0 { x } else { y };
        if c.fifo & 1 != 0 {
            self.output.extend(
                (0..4).map(|byte| {
                    (c.fill != 0 || index as usize * 4 + byte < end).then_some(z[byte])
                }),
            );
            self.given += 1;
        }
        let held = match c.shifter {
            Shifter::Byte { .. } => {
                let last = if c.shift_in == 1 {
                    self.constant
                } else {
                    self.wrap
                };
                let end = if index == 3 { last } else { next };
                [bank[1], bank[2], bank[3], end]
            }
            _ => bank,
        };
        let banks = if c.bank & 2 == 0 { z } else { held };
        let mut taken = false;
        let shift = |register: &mut [Word; 4], word: Word| {
            register.rotate_left(1);
            register[3] = word;
        };
        if c.clock & 1 != 0 {
            taken |= c.r == 1;
            let word = [x, y, self.r[0]][usize::from(c.r)];
            shift(&mut self.r, word);
        }
        if c.clock & 2 != 0 {
            taken |= c.bank & 3 == 1;
            shift(&mut self.w, banks);
        }
        if c.clock & 8 != 0 {
            taken |= c.bank & 3 == 1;
            shift(&mut self.s, banks);
        }
        if c.clock & 4 != 0 && c.load_key {
            shift(&mut self.key, z);
        }
        taken |= c.fifo & 1 != 0 && c.bank & 1 != 0;
        if cipher && !(taken && c.cipher) {
            return self.fault(pc, "nothing takes the cipher's result");
        }
        Ok(())
    }
}

fn words(bytes: &[u8]) -> impl Iterator<Item = Word> + '_ {
    bytes.as_chunks::<4>().0.iter().copied()
}

/// One CCMP transfer, with the commands [`super::engine`] gives.
struct Frame<'a> {
    key: [u8; 16],
    nonce: [u8; 13],
    aad: &'a [u8],
}

impl Frame<'_> {
    fn load_key(&self, model: &mut Model<'_>) -> Result<(), String> {
        model.input = words(&self.key).collect();
        model.run(Event::Key)
    }

    /// With the key loaded. Returns the output and the status.
    fn run(
        &self,
        model: &mut Model<'_>,
        data: &[u8],
        length: usize,
        decrypt: bool,
    ) -> Result<(Vec<u8>, u8), String> {
        let seal = u8::from(!decrypt);
        let mut context = vec![1];
        context.extend(self.nonce);
        context.extend((length as u16).to_be_bytes());
        model.input = words(&context).collect();
        model.run(Event::Context)?;
        let mut aad = (self.aad.len() as u16).to_be_bytes().to_vec();
        aad.extend(self.aad);
        aad.resize(32, 0);
        let last = hardware_aad_tail_command(self.aad.len()).ok_or("length of the AAD")?;
        for (block, command) in aad.chunks(16).zip([3, last as u8 & 0xf]) {
            model.input = words(block).collect();
            model.run(Event::Aad(command - u8::from(decrypt)))?;
        }
        // The DMA reads on past the payload. This is what the lab that
        // recorded `model_vectors.txt` had there.
        let mut source = data.to_vec();
        source.resize(data.len().next_multiple_of(4), 0);
        source.resize(length.next_multiple_of(16) + 48, 0xee);
        model.input = words(&source).collect();
        model.output.clear();
        let mut left = length;
        while left > 16 {
            model.run(Event::Payload(seal, 16))?;
            left -= 16;
        }
        model.run(Event::Payload(8 | seal, left))?;
        if model.status & 8 != 0 {
            if left + 8 <= 16 {
                return Err("wants to go on after the end of the MIC".into());
            }
            model.run(Event::Finish(seal))?;
        }
        let wanted = length + if decrypt { 0 } else { 8 };
        let output = model.output.get(..wanted).ok_or("too little output")?;
        let output = output.iter().copied().collect::<Option<Vec<u8>>>();
        let output = output.ok_or("output from a tail")?;
        Ok((output, model.status))
    }

    fn reference(&self, payload: &[u8]) -> Vec<u8> {
        use ccm::aead::AeadInPlace;
        use ccm::consts::{U8, U13};
        let mut sealed = payload.to_vec();
        let mic = ccm::Ccm::<aes::Aes128, U8, U13>::new(&self.key.into())
            .encrypt_in_place_detached(&self.nonce.into(), self.aad, &mut sealed)
            .unwrap();
        sealed.extend(mic);
        sealed
    }
}

/// Bytes that differ between seeds and positions.
fn bytes<const N: usize>(seed: usize) -> [u8; N] {
    let mut state = seed as u32 ^ 0x9e37_79b9;
    core::array::from_fn(|_| {
        state = state.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
        (state >> 24) as u8
    })
}

const AAD_LENGTHS: [usize; 4] = [22, 24, 28, 30];

/// The model against the chip, on programs that go wrong.
#[test]
fn model_matches_the_chip() {
    let hex = |text: &str| -> Vec<u8> {
        let digits = text.as_bytes().chunks(2);
        digits
            .map(|pair| u8::from_str_radix(str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    };
    let frame = Frame {
        key: core::array::from_fn(|i| i as u8),
        nonce: hex("0312422a3770070123456789ab").try_into().unwrap(),
        aad: &hex("88412005b6ff014312422a377007ffffffffffff00000300"),
    };
    let mut program = Vec::new();
    let mut runs = 0;
    for line in include_str!("model_vectors.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
    {
        let fields: Vec<_> = line.split(' ').collect();
        if let ["program", bytes] = fields[..] {
            program.extend(hex(bytes));
            continue;
        }
        let [at, value, direction, input, output, status] = fields[..] else {
            panic!("{line}");
        };
        let mut damaged = program.clone();
        damaged[usize::from_str_radix(at, 16).unwrap()] = hex(value)[0];
        let (input, decrypt) = (hex(input), direction == "open");
        let length = input.len() - if decrypt { 8 } else { 0 };
        let mut model = Model::new(&damaged);
        let result = frame
            .load_key(&mut model)
            .and_then(|()| frame.run(&mut model, &input, length, decrypt));
        let result = result.map(|(output, status)| (output, status & 1));
        assert_eq!(result, Ok((hex(output), status.parse().unwrap())), "{line}");
        runs += 1;
    }
    assert!(runs > 100);
}

#[test]
fn program_matches_rustcrypto() {
    let mut model = Model::new(&PROGRAM);
    for length in (1..=100).chain([255, 256, 257, 511, 1500, 1506]) {
        let aad = bytes::<30>(length + 1);
        let frame = Frame {
            key: bytes(length),
            nonce: bytes(length + 2),
            aad: &aad[..AAD_LENGTHS[length % 4]],
        };
        let payload = &bytes::<1506>(length + 3)[..length];
        let sealed = frame.reference(payload);

        // As the driver does, load the key once and use it for both.
        frame.load_key(&mut model).unwrap();
        let (output, _) = frame.run(&mut model, payload, length, false).unwrap();
        assert_eq!(output, sealed, "encrypting {length} bytes");
        let (output, status) = frame.run(&mut model, &sealed, length, true).unwrap();
        assert_eq!(output, payload, "decrypting {length} bytes");
        assert_eq!(status & 1, 1, "good MIC, {length} bytes");
        let (output, _) = frame.run(&mut model, payload, length, false).unwrap();
        assert_eq!(output, sealed, "with the key still loaded, {length} bytes");
    }
}

#[test]
fn program_rejects_changed_frames() {
    let mut model = Model::new(&PROGRAM);
    for length in 1..=33 {
        let aad = bytes::<24>(length + 1);
        let frame = Frame {
            key: bytes(length),
            nonce: bytes(length + 2),
            aad: &aad,
        };
        let sealed = frame.reference(&bytes::<33>(length + 3)[..length]);
        frame.load_key(&mut model).unwrap();
        let (_, status) = frame.run(&mut model, &sealed, length, true).unwrap();
        assert_eq!(status & 1, 1, "unchanged, {length} bytes");
        for bit in 0..sealed.len() * 8 {
            let mut changed = sealed.clone();
            changed[bit / 8] ^= 1 << (bit % 8);
            let (_, status) = frame.run(&mut model, &changed, length, true).unwrap();
            assert_eq!(status & 1, 0, "bit {bit} of {length} bytes");
        }
    }
}

#[test]
fn settings_of_an_earlier_transfer_do_not_matter() {
    let aad = bytes::<24>(1);
    let frame = Frame {
        key: bytes(2),
        nonce: bytes(3),
        aad: &aad,
    };
    let payload = bytes::<21>(4);
    let sealed = frame.reference(&payload);
    let settings = [0, 0xf].into_iter().flat_map(|clock| {
        [(0, B::Zero), (2, B::Zero), (0, B::Bank), (2, B::Bank)]
            .into_iter()
            .flat_map(move |(a, b)| {
                (0..3).flat_map(move |r| {
                    (0..8).flat_map(move |bank| {
                        (0..3).map(move |fill| Controls {
                            clock,
                            a,
                            b,
                            r,
                            bank,
                            fill,
                            ..Controls::default()
                        })
                    })
                })
            })
    });
    for controls in settings {
        let mut model = Model::new(&PROGRAM);
        model.controls = controls;
        frame.load_key(&mut model).unwrap();
        let output = frame.run(&mut model, &payload, 21, false).map(|run| run.0);
        assert_eq!(output.as_ref(), Ok(&sealed), "{controls:?}");
    }
}
