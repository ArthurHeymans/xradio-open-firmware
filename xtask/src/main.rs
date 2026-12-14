mod docs;
mod image;
#[cfg(test)]
mod image_tests;
mod site;
mod stack;
mod verify;
use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const USAGE: &str = "usage: cargo xtask <command>
  verify [fast|full]          checks to pass before review (default fast)
  check                       stack-depth check of the linked runtime
  image [output-directory]    build the bootloader, runtime and SDD images
  kani                        the Kani proofs
  miri                        the firmware's host tests under Miri
  docs                        generate the register pages
  check-site SITE [BASEURL]   check a built copy of the manual";

fn build(root: &Path, target_dir: &Path, target: &str, bin: &str) -> Result<PathBuf> {
    let status = Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--release",
            "-p",
            "xr819-firmware",
            "--features",
            "xr819",
            "--bin",
            bin,
            "--target",
            target,
            "-Zbuild-std=core",
            "--target-dir",
        ])
        .arg(target_dir)
        .current_dir(root)
        .status()
        .context("running nightly Cargo")?;
    ensure!(status.success(), "build failed: {bin}");
    Ok(target_dir.join(target).join("release").join(bin))
}

fn runtime_elf(root: &Path, target: &Path) -> Result<Vec<u8>> {
    Ok(fs::read(build(
        root,
        target,
        "thumbv5te-none-eabi",
        "hif-startup",
    )?)?)
}

fn image(root: &Path, target: &Path, out: &Path) -> Result<()> {
    let fw = image::runtime(&runtime_elf(root, target)?)?;
    let boot = build(root, target, "armv5te-none-eabi", "download-boot-sectioned")?;
    let boot = image::bootstrap(&fs::read(boot)?)?;
    fs::create_dir_all(out)?;
    let sdd = fs::read(root.join("firmware/sdd_xr819.bin"))?;
    for (name, bytes) in [
        ("boot_xr819_open.bin", boot),
        ("fw_xr819_open.bin", fw),
        ("sdd_xr819_open.bin", sdd),
    ] {
        let p = out.join(name);
        fs::write(&p, bytes)?;
        println!("{}", p.display());
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let target = env::current_dir()?.join(
        env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("target")),
    );
    let check = || stack::check(&runtime_elf(root, &target)?);
    match args[..] {
        ["verify", ref tier @ ..] if tier.len() <= 1 => verify::run(
            root,
            verify::Tier::parse(tier.first().copied())?,
            check,
            || image(root, &target, &target.join("images")),
        ),
        ["check"] => check(),
        ["image"] => image(root, &target, &target.join("images")),
        ["image", out] => image(root, &target, Path::new(out)),
        ["kani"] => verify::kani(root),
        ["miri"] => verify::miri(root),
        ["docs"] => docs::generate(root),
        ["check-site", site] => site::check(Path::new(site), ""),
        ["check-site", site, baseurl] => site::check(Path::new(site), baseurl),
        _ => anyhow::bail!("{USAGE}"),
    }
}
