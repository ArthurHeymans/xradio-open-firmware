//! `cargo xtask verify`: the checks a change has to pass, at the tiers CI runs.
use anyhow::{Context, Result, ensure};
use std::{path::Path, process::Command};

/// How much to run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tier {
    /// Formatting, Clippy for host and ARM, tests, the generated register
    /// pages, the stack check and the images. This is the `xr819` CI job.
    Fast,
    /// `Fast`, then Kani's proofs and Miri over the host tests.
    Full,
}

impl Tier {
    pub fn parse(arg: Option<&str>) -> Result<Self> {
        match arg {
            None | Some("fast") => Ok(Self::Fast),
            Some("full") => Ok(Self::Full),
            Some(other) => anyhow::bail!("unknown tier {other:?}; expected fast or full"),
        }
    }
}

const FAST: &[&[&str]] = &[
    &["fmt", "--all", "--", "--check"],
    &[
        "clippy",
        "--locked",
        "-p",
        "xtask",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ],
    &[
        "clippy",
        "--locked",
        "-p",
        "xr819-firmware",
        "--lib",
        "--tests",
        "--",
        "-D",
        "warnings",
    ],
    // The ARM-only code. The two executables target different ARM ISAs, so
    // each is checked on its real target.
    &[
        "clippy",
        "--locked",
        "--release",
        "-p",
        "xr819-firmware",
        "--features",
        "xr819",
        "--lib",
        "--bin",
        "hif-startup",
        "--target",
        "thumbv5te-none-eabi",
        "-Zbuild-std=core",
        "--",
        "-D",
        "warnings",
    ],
    &[
        "clippy",
        "--locked",
        "--release",
        "-p",
        "xr819-firmware",
        "--features",
        "xr819",
        "--bin",
        "download-boot-sectioned",
        "--target",
        "armv5te-none-eabi",
        "-Zbuild-std=core",
        "--",
        "-D",
        "warnings",
    ],
    &["test", "--locked", "--workspace"],
];

pub fn cargo(root: &Path, args: &[&str]) -> Result<()> {
    println!("==> cargo {}", args.join(" "));
    let status = Command::new(env!("CARGO"))
        .args(args)
        .current_dir(root)
        .status()
        .context("running Cargo")?;
    ensure!(status.success(), "cargo {} failed", args.join(" "));
    Ok(())
}

/// Kani's proofs, by exact name: a renamed or deleted proof fails here.
pub const KANI_HARNESSES: &[&str] =
    &["rx_reorder::proofs::every_step_keeps_frames_whole_and_ordered"];

pub fn kani(root: &Path) -> Result<()> {
    let mut args = vec!["kani", "--lib", "-p", "xr819-firmware", "--exact"];
    for harness in KANI_HARNESSES {
        args.extend(["--harness", harness]);
    }
    cargo(root, &args)
}

/// Miri over the firmware's host tests.
pub fn miri(root: &Path) -> Result<()> {
    cargo(
        root,
        &["miri", "test", "--locked", "-p", "xr819-firmware", "--lib"],
    )
}

pub fn run(
    root: &Path,
    tier: Tier,
    stack_check: impl FnOnce() -> Result<()>,
    images: impl FnOnce() -> Result<()>,
) -> Result<()> {
    for args in FAST {
        cargo(root, args)?;
    }
    println!("==> cargo xtask docs");
    crate::docs::generate(root)?;
    println!("==> cargo xtask check");
    stack_check()?;
    println!("==> cargo xtask image");
    images()?;
    if tier == Tier::Full {
        kani(root)?;
        miri(root)?;
    }
    let tier = match tier {
        Tier::Fast => "fast",
        Tier::Full => "full",
    };
    println!("verify {tier}: passed");
    Ok(())
}
