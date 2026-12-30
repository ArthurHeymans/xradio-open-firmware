---
title: AES engine microcode
nav_title: AES microcode
description: The microprogrammed processor inside the XR819 AES engine, its registers, instruction set and timing.
---
The [AES engine](aes.html) is a small processor around a hardware AES and SMS4 core. It runs a program of up to 512 bytes that the firmware uploads through `INIT_PORT`. Without a program it does nothing: a firmware that skipped the upload after a chip reset timed out on its first CCMP transfer.

Everything here was measured on an XR819 on 2026-12-30, by running test programs on the engine and comparing the results with software AES and SMS4, unless marked otherwise. There is no vendor documentation, and the mnemonics are this manual's own.

## Loading and starting

Write 0 to `COMMAND_STATUS`, then one program byte per 32-bit write to `INIT_PORT`, with bit 31 set on the first, then `0x9000` to `COMMAND_STATUS`. Registers and selections keep their values across an upload.

Bytes 0 to 3 are entry points in the first 256 bytes. The code starts at byte 6.

| Byte | Runs when |
|---|---|
| 0 | A command with bit 8 set: load a key |
| 1 | A command with bit 9 set: load the context |
| 2 | A command with bit 10 set, and once for each 16-byte block of a DMA transfer |
| 3 | A command with bit 11 set, and after the last block if the program left status bit 3 set and more than 16 bytes of data and MIC remained |
| 4, 5 | Never seen to run |

A DMA transfer runs entry 2 once per block, so each run may take one block from the input and push one block to the output. A transfer of length 0 runs no entry: it raises the completion interrupt without checking or writing a MIC, leaves STATUS as it was, and made the MIC check of the next frame fail. The firmware refuses empty payloads, and its program clears STATUS for every frame.

## Registers and buses

| Register | Width | Use |
|---|---|---|
| R | 128 | Operand A. Its last word can be incremented. |
| W, S | 128 | Two banks of operand B. One is selected at a time. |
| K | 2 × 128 | Two key slots |
| ACC | 4 | Accumulator |
| CNT | 4 | Counter |
| STATUS | 4 | Bits 3:0 of `COMMAND_STATUS`. Bit 0 is `AUTH_OK`. |

Data moves in *streams* of four 32-bit words. During a stream every register whose clock is enabled shifts in a new value while its old value shifts out, so one stream can read a register and replace it.

```text
X = A xor B            A: nothing, IN or R        B: nothing, IN, W or S
Y = B xor CIPHER       CIPHER: the result of the block cipher, or nothing
Z = X or Y             selected by 68 to 6f; feeds W, S, K and the output FIFO
```

X and Y share operand B. Selecting it for one changes it for the other.

Settings outlive a command, an upload and a write of `0x9000`. A program that puts the key on X must select it for Z before loading, or K takes whatever is on Y.

## Instructions

Instructions take one byte, except branches (two) and the four-way branch (five). `n` is the low digit.

### Program flow

| Byte | Meaning |
|---|---|
| `00` | No operation |
| `01` | Wait for the next event, which starts at its entry point |
| `02 aa`, `03 aa` | Call address `0aa` or `1aa` |
| `04 aa`, `05 aa` | Branch if zero, if not zero |
| `06 aa`, `07 aa` | Branch if borrow or no carry, if carry |
| `08 aa bb cc dd` | Branch to one of four addresses by ACC bits 1:0 <span class="tag inferred">inferred</span> |
| `09` | Return |
| `80`, `90` | Skip the next instruction if ACC is zero, if ACC is not zero |
| `8n`, `9n` | The same, skipping 4*n* + 1 bytes |

Branches stay inside their 256-byte page and have no delay slot. The flags come from the last ACC or CNT instruction. Whether a return address survives a second call is not known.

### Streams and waiting

| Byte | Meaning |
|---|---|
| `11`–`14` | Start a stream of 1 to 4 words |
| `1b` | Load the cipher from X and the key from K, and start it |
| `0b` | Wait for the cipher, whose result leaves as a stream |
| `0c` | Wait for a stream |
| `0e` | Wait for the shifter, after `1f` |
| `34`–`37` | Streams use no FIFO, push Z to the output (`35`), take IN from the input (`36`), or both (`37`) |

### Data path

| Byte | Meaning |
|---|---|
| `2n` | Clock R (bit 0), W (bit 1), K (bit 2) and S (bit 3) |
| `4n` | X: A is IN (bit 0) or R (bit 1); B is IN (bit 2) or the selected bank (bit 3) |
| `5n` | Y: B as for `4n` (bits 2 and 3), xor CIPHER (bit 0), xor the selected bank (bit 1) |
| `60`, `61`, `62`, `66` | R loads X, Y, itself or K |
| `68`, `69` | Select bank W; W and S load X, or Y; Z is the same bus |
| `6a`, `6b` | Select bank W; W and S load W; Z is X, or Y |
| `6c`, `6d` | Select bank S; W and S load X, or Y; Z is the same bus |
| `6e`, `6f` | Select bank S; W and S load S; Z is X, or Y |
| `7c`, `7d`, `7e`, `7f` | A stream loads no key slot, slot 1, slot 0 or both |
| `19` | Add 1 to the last word of R, big-endian. Only while the cipher is idle: while it runs, the bytes of R are permuted as well. Loading R four instructions later, or a second `19` directly after, gave wrong results. |
| `1d` | Add 1 and permute the bytes of R. The vendor uses it while the cipher runs. |

### Shifter

These act on the selected bank in the next stream.

| Byte | Meaning |
|---|---|
| `3c` | No shift |
| `3d` | Rotate left by one byte. `38` rotates; `39` shifts in the constant byte; `3a` and `3b` shift in zero. |
| `3f` | Reverse the bytes of each word |
| `1f` | Rotate left by `ROT` bytes. It moves whole words first, so enable the bank's clock and wait with `0e`. |
| `1e` | Rotate left by `ROT` bits 2:0. With `ROT` bit 3 set, a carry adds `0x87`: multiplication by 2, 4… in GF(2<sup>128</sup>), as CMAC needs. |

### Accumulator and counter

| Byte | Meaning |
|---|---|
| `a0` | ACC = `COMMAND_STATUS` command bits 3:0. In a DMA transfer bit 3 is set only for the last block. |
| `a1` | ACC = STATUS |
| `a2` | ACC = the bytes in this block of a DMA transfer, modulo 16; for other commands, command bits 7:4 <span class="tag inferred">inferred</span> |
| `a4` | ACC = flags. Bit 1 is set if X was zero throughout the last stream. |
| `a8` | ACC = CNT |
| `a5`, `a6`, `a7` | Rotate ACC left by 1, 2 or 3 bits |
| `cn`, `dn`, `en`, `fn` | ACC = *n*, ACC and *n*, ACC or *n*, ACC xor *n* |
| `b0`–`b4` | CNT = the source of `a0`–`a3`, or ACC |
| `b5`, `b6`, `b7` | CNT = CNT and, or, xor ACC |
| `b8` | Exchange CNT and ACC |
| `b9`, `a9` | CNT = CNT − ACC, or only set the flags |
| `ba`, `bb` | CNT = CNT − 1, CNT + 1 |

### Settings from the accumulator

| Byte | Meaning |
|---|---|
| `ad` | STATUS = ACC. Bit 3 asks for entry 3. |
| `ae` | `TAIL`: replace the last ACC bytes on X and Y in the next stream or cipher transfer, whatever it moves. Then it is 0 again. |
| `be` | `FILL`: what replaces them, below |
| `af` | `ROT` |
| `bc` | Shift ACC into the constant byte, high digit first |
| `bd` | Cipher: bits 3:2 are 0 for AES-128 or 3 for SMS4, bit 1 is the key slot. Both only encrypt. |

In the tail, the operands chosen by `4n` and `5n` and the cipher's result do not count. `FILL` chooses new ones, which are combined with xor:

| `FILL` | X in the tail | Y in the tail |
|---|---|---|
| Bit 0 | A′: IN if A is R, otherwise R | |
| Bit 1 | B′: IN if B is the bank, otherwise the bank | B′ |
| Bit 2 | | The bank |

With `FILL` 0 the tail is zero. For example, X = R xor IN with bit 1 set gives R xor IN up to the tail and the selected bank in it. This merges two registers at any byte in one stream.

### Output

A stream of four words pushes four words. With `FILL` 0, zeros in the tail reached memory when more output followed and did not at the end of a transfer, so do not rely on either. The DMA writes bytes in order up to the length of the transfer, and drops the rest. When the destination is not word-aligned, the last bytes reach memory only once another word has been pushed.

### Not understood

`0a`, `0d`, `0f`, `18`, `1a`, `1c`, `30`–`33`, `3e`, `a3`, `aa`–`ac` and `bf`. `1a` starts the cipher like `1b`; `3e` rotated bytes within words in one test and within the block in another.

## Timing

The engine executes one instruction in about 21 ns. These take longer:

| Instructions | Cycles |
|---|---|
| A branch that is taken | 2 |
| A call and its return | 3 |
| `0c` | At least 3, and until 3 after the stream's last word moved. The model assumes the same for `0b` <span class="tag inferred">inferred</span>. |
| `1f` and `0e` | 2 to 14: one to start, one for each whole word but at least one, and 5, 10 or 5 more for 1, 2 or 3 odd bytes |

Word *k* of a stream, counted from 0, moves *k* cycles after the start with the clocks and routes set until then. An instruction directly after `14` therefore affects words 2 and 3.

The cipher moves words in the same way, without a stream:

| Cycles after `1b` | Event |
|---|---|
| 5 to 8 | It reads X. The instructions that set it up may change from cycle 8 on. The key register needs no clock. |
| 47 to 50 | The AES result leaves on Y. Its destination must be selected by the instruction in cycle 46. SMS4 is 6 cycles faster. |

The cipher does not hold its result: a word that no register takes is lost.

After `0b` or `0c`, clocks and routes may change at once. Streams that had to wait for their input were not tested.

## Programs

| Program | Size | Purpose |
|---|---|---|
| This firmware's | under 512 bytes | CCMP. [`src/crypto/microcode.rs`](https://github.com/ArthurHeymans/xradio-open-firmware/blob/main/src/crypto/microcode.rs) holds the source, assembled at compile time. |
| Vendor AES | 430 bytes | CCMP, and CMAC for protected management frames |
| Vendor SMS4 | 330 bytes | WAPI |

The vendor firmware uploads whichever of its programs a frame needs. In 200 transfers each with random keys and lengths, the CMAC results of the first and the WAPI encryption results of the second matched a software model.

This firmware's program takes the same commands for CCMP as the vendor's and does not support CMAC. It was tested against a software model with payloads of 1 to 69 bytes, and every third length up to 478, for encryption, decryption and rejection of a changed frame, and at all four byte alignments. A 480-byte payload takes 48 µs, against 40 µs for the vendor's program.

On the host, `cargo test` runs the program in [a model of the engine](https://github.com/ArthurHeymans/xradio-open-firmware/blob/main/src/crypto/model.rs) that follows this page cycle by cycle and refuses what is not measured. It covers the instructions the program uses, not the alignment of the DMA or the engine's registers. The model was compared with the chip on programs with one random byte changed. Of about 21,000 results it gave, the chip differed in 8; [a sample](https://github.com/ArthurHeymans/xradio-open-firmware/blob/main/src/crypto/model_vectors.txt) is part of the test.
