# XRadio open firmware

Firmware for the XRadio XR819 Wi-Fi chip, written in Rust.

```sh
cargo xtask image
```

The bootloader, firmware and radio configuration file (`sdd_xr819.bin`) are
written to `target/images/`. Install them in `/lib/firmware/xr819/`.

`cargo xtask verify` runs the `xr819` CI job: formatting, Clippy for the host
and both ARM targets, the tests, the register pages, the
[stack check](docs/stack-check.md) and the images. `cargo xtask verify full`
adds the Kani proofs, run in a separate CI job, and Miri over the host tests,
which takes about 20 minutes and is not run in CI: the firmware's `unsafe` is
ARM-only.

[Documentation](https://arthurheymans.github.io/xradio-open-firmware/)

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option. This covers the source, the built
images and `firmware/sdd_xr819.bin`.
