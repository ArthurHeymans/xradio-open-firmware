//! The copy, fill and unsigned 32-bit division helpers the compiler calls,
//! in ARM state. They replace the weak ones of `compiler_builtins`, which
//! this image would get as Thumb code, without conditional execution or a
//! count of leading zeros. Most copies on the frame paths are 3 to 20
//! octets long, so what counts is the way to the first transfer: nothing is
//! saved on the stack.

use core::arch::asm;

/// Copies upwards. Also right for overlapping buffers when `to` is below
/// `from`: every transfer loads before it stores.
#[inline(always)]
#[instruction_set(arm::a32)]
unsafe fn copy_up(to: *mut u8, from: *const u8, length: usize) {
    // SAFETY: the caller owns both ranges; only `length` octets of each are
    // accessed, in units their alignment allows.
    unsafe {
        asm!(
            "orr r3, r0, r1",
            "tst r3, #3",
            "bne 3f",
            // Word aligned: 8 octets at a time, then 4, 2 and 1.
            "subs r2, r2, #8",
            "blo 2f",
            "1:",
            "ldm r1!, {{r3, r12}}",
            "subs r2, r2, #8",
            "stm r0!, {{r3, r12}}",
            "bhs 1b",
            "2:",
            "tst r2, #4",
            "ldrne r3, [r1], #4",
            "strne r3, [r0], #4",
            "movs r3, r2, lsl #31",
            "ldrhcs r3, [r1], #2",
            "strhcs r3, [r0], #2",
            "ldrbmi r3, [r1]",
            "strbmi r3, [r0]",
            "b 5f",
            // Unaligned: two octets at a time.
            "3:",
            "subs r2, r2, #2",
            "blo 4f",
            "33:",
            "ldrb r3, [r1], #1",
            "ldrb r12, [r1], #1",
            "subs r2, r2, #2",
            "strb r3, [r0], #1",
            "strb r12, [r0], #1",
            "bhs 33b",
            "4:",
            "tst r2, #1",
            "ldrbne r3, [r1]",
            "strbne r3, [r0]",
            "5:",
            inout("r0") to => _,
            inout("r1") from => _,
            inout("r2") length => _,
            out("r3") _,
            out("r12") _,
            options(nostack),
        );
    }
}

/// Copies downwards, for `to` inside the source.
#[inline(always)]
#[instruction_set(arm::a32)]
unsafe fn copy_down(to: *mut u8, from: *const u8, length: usize) {
    // SAFETY: as for `copy_up`.
    unsafe {
        asm!(
            "orr r3, r0, r1",
            "tst r3, #3",
            "bne 2f",
            // Word aligned: the octets after the last whole word, then words.
            "1:",
            "tst r2, #3",
            "beq 3f",
            "sub r2, r2, #1",
            "ldrb r3, [r1, r2]",
            "strb r3, [r0, r2]",
            "b 1b",
            "3:",
            "subs r2, r2, #4",
            "ldrhs r3, [r1, r2]",
            "strhs r3, [r0, r2]",
            "bhi 3b",
            "b 5f",
            "2:",
            "subs r2, r2, #1",
            "ldrbhs r3, [r1, r2]",
            "strbhs r3, [r0, r2]",
            "bhi 2b",
            "5:",
            in("r0") to,
            in("r1") from,
            inout("r2") length => _,
            out("r3") _,
            options(nostack),
        );
    }
}

#[inline(always)]
#[instruction_set(arm::a32)]
unsafe fn fill(to: *mut u8, length: usize, value: u32) {
    // SAFETY: as for `copy_up`.
    unsafe {
        asm!(
            "tst r0, #3",
            "bne 3f",
            "and r2, r2, #0xff",
            "orr r2, r2, r2, lsl #8",
            "orr r2, r2, r2, lsl #16",
            "mov r3, r2",
            "subs r1, r1, #8",
            "blo 2f",
            "1:",
            "subs r1, r1, #8",
            "stm r0!, {{r2, r3}}",
            "bhs 1b",
            "2:",
            "tst r1, #4",
            "strne r2, [r0], #4",
            "movs r3, r1, lsl #31",
            "strhcs r2, [r0], #2",
            "strbmi r2, [r0]",
            "b 5f",
            "3:",
            "subs r1, r1, #1",
            "strbhs r2, [r0], #1",
            "bhi 3b",
            "5:",
            inout("r0") to => _,
            inout("r1") length => _,
            inout("r2") value => _,
            out("r3") _,
            options(nostack),
        );
    }
}

macro_rules! copies {
    ($($name:ident)*) => {$(
        /// # Safety
        /// As for `memcpy`.
        #[unsafe(no_mangle)]
        #[instruction_set(arm::a32)]
        pub unsafe extern "C" fn $name(to: *mut u8, from: *const u8, length: usize) {
            // SAFETY: the caller's contract.
            unsafe { copy_up(to, from, length) }
        }
    )*};
}
copies!(__aeabi_memcpy __aeabi_memcpy4 __aeabi_memcpy8);

macro_rules! moves {
    ($($name:ident)*) => {$(
        /// # Safety
        /// As for `memmove`.
        #[unsafe(no_mangle)]
        #[instruction_set(arm::a32)]
        pub unsafe extern "C" fn $name(to: *mut u8, from: *const u8, length: usize) {
            let ahead: u32;
            // SAFETY: arithmetic on registers only. In assembly because
            // `wrapping_sub` is a call to Thumb code from here.
            unsafe {
                asm!(
                    "sub {ahead}, {to}, {from}",
                    ahead = lateout(reg) ahead,
                    to = in(reg) to as u32,
                    from = in(reg) from as u32,
                    options(pure, nomem, nostack, preserves_flags),
                );
            }
            // `to` below `from`, or at or beyond its end.
            if ahead >= length as u32 {
                // SAFETY: the caller's contract; copying up is right here.
                unsafe { copy_up(to, from, length) }
            } else {
                // SAFETY: the caller's contract.
                unsafe { copy_down(to, from, length) }
            }
        }
    )*};
}
moves!(__aeabi_memmove __aeabi_memmove4 __aeabi_memmove8);

macro_rules! fills {
    ($($set:ident $clear:ident)*) => {$(
        /// # Safety
        /// As for `memset`, with the last two arguments swapped.
        #[unsafe(no_mangle)]
        #[instruction_set(arm::a32)]
        pub unsafe extern "C" fn $set(to: *mut u8, length: usize, value: u32) {
            // SAFETY: the caller's contract.
            unsafe { fill(to, length, value) }
        }

        /// # Safety
        /// As for `memset`.
        #[unsafe(no_mangle)]
        #[instruction_set(arm::a32)]
        pub unsafe extern "C" fn $clear(to: *mut u8, length: usize) {
            // SAFETY: the caller's contract.
            unsafe { fill(to, length, 0) }
        }
    )*};
}
fills!(__aeabi_memset __aeabi_memclr __aeabi_memset4 __aeabi_memclr4 __aeabi_memset8 __aeabi_memclr8);

/// Quotient and remainder: shift and subtract, from the first quotient bit
/// that can be set. Rust checks for a zero divisor before it divides.
#[inline(always)]
#[instruction_set(arm::a32)]
fn divide(numerator: u32, divisor: u32) -> (u32, u32) {
    let (quotient, remainder): (u32, u32);
    // SAFETY: arithmetic on registers only.
    unsafe {
        asm!(
            "mov r2, r0",
            "mov r0, #0",
            "cmp r1, #0",
            "beq 2f",
            "cmp r2, r1",
            "blo 2f",
            "clz r3, r1",
            "clz r12, r2",
            "sub r3, r3, r12",
            "1:",
            "cmp r2, r1, lsl r3",
            "adc r0, r0, r0",
            "subcs r2, r2, r1, lsl r3",
            "subs r3, r3, #1",
            "bpl 1b",
            "2:",
            inout("r0") numerator => quotient,
            in("r1") divisor,
            out("r2") remainder,
            out("r3") _,
            out("r12") _,
            options(pure, nomem, nostack),
        );
    }
    (quotient, remainder)
}

#[unsafe(no_mangle)]
#[instruction_set(arm::a32)]
pub extern "C" fn __aeabi_uidiv(numerator: u32, divisor: u32) -> u32 {
    divide(numerator, divisor).0
}

/// The quotient in r0 and the remainder in r1: a little-endian `u64`.
#[unsafe(no_mangle)]
#[instruction_set(arm::a32)]
pub extern "C" fn __aeabi_uidivmod(numerator: u32, divisor: u32) -> u64 {
    let (quotient, remainder) = divide(numerator, divisor);
    (remainder as u64) << 32 | quotient as u64
}
