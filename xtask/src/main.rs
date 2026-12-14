//! Cargo `xtask` build, macOS `.app` bundling, icon conversion, Info.plist generation, and codesigning.

use std::env;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use plist::{Dictionary, Value};

const BUNDLE_ID: &str = "io.github.krishpotanwar.alttab-rust";
const APP_DISPLAY_NAME: &str = "AltTab Rust";
const BIN_NAME: &str = "AltTab";
const DEPLOYMENT_TARGET: &str = "12.0";

struct BundleConfig {
    release: bool,
    universal: bool,
    sign_identity: String,
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("bundle") => match parse_bundle_config(&args[1..]).and_then(run_bundle) {
            Ok(app_path) => {
                println!("Built app bundle at {}", app_path.display());
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("xtask bundle error: {err}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!(
                "Usage: cargo run -p xtask -- bundle [--release] [--universal] [--sign <identity>]"
            );
            ExitCode::FAILURE
        }
    }
}

fn parse_bundle_config(args: &[String]) -> Result<BundleConfig, String> {
    let mut cfg = BundleConfig {
        release: false,
        universal: false,
        sign_identity: "-".to_string(),
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--release" => cfg.release = true,
            "--universal" => cfg.universal = true,
            "--sign" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--sign requires an identity argument".to_string())?;
                cfg.sign_identity = val.clone();
                i += 1;
            }
            other => return Err(format!("Unknown argument: {other}")),
        }
        i += 1;
    }
    Ok(cfg)
}

fn repo_root() -> Result<PathBuf, String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "Unable to determine workspace root from CARGO_MANIFEST_DIR".to_string())
}

fn run_bundle(cfg: BundleConfig) -> Result<PathBuf, String> {
    let root = repo_root()?;
    let profile_dir = if cfg.release { "release" } else { "debug" };
    let dist_dir = root.join("dist");
    let app_dir = dist_dir.join(format!("{APP_DISPLAY_NAME}.app"));
    let contents_dir = app_dir.join("Contents");
    let macos_dir = contents_dir.join("MacOS");
    let res_dir = contents_dir.join("Resources");

    if app_dir.exists() {
        fs::remove_dir_all(&app_dir).map_err(|e| format!("remove old app bundle: {e}"))?;
    }
    fs::create_dir_all(&macos_dir).map_err(|e| format!("create MacOS dir: {e}"))?;
    fs::create_dir_all(&res_dir).map_err(|e| format!("create Resources dir: {e}"))?;

    let dest_bin = macos_dir.join(BIN_NAME);
    if cfg.universal {
        let arm_bin = build_target(&root, cfg.release, Some("aarch64-apple-darwin"))?;
        let x86_bin = build_target(&root, cfg.release, Some("x86_64-apple-darwin"))?;
        run_checked(
            Command::new("lipo").args([
                "-create",
                arm_bin.to_string_lossy().as_ref(),
                x86_bin.to_string_lossy().as_ref(),
                "-output",
                dest_bin.to_string_lossy().as_ref(),
            ]),
            "lipo universal binary",
        )?;
    } else {
        let native_bin = build_target(&root, cfg.release, None)?;
        fs::copy(&native_bin, &dest_bin)
            .map_err(|e| format!("copy {profile_dir} binary from {}: {e}", native_bin.display()))?;
    }

    let mut perms = fs::metadata(&dest_bin)
        .map_err(|e| format!("stat binary: {e}"))?
        .permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&dest_bin, perms).map_err(|e| format!("chmod binary: {e}"))?;

    copy_bundle_resources(&root, &res_dir)?;
    build_icns(&root, &res_dir)?;
    write_info_plist(&contents_dir)?;

    let entitlements = root.join("alt_tab_macos.entitlements");
    let entitlements_str = entitlements.to_string_lossy();
    let app_dir_str = app_dir.to_string_lossy();
    let sign_args = [
        "--force",
        "--deep",
        "--entitlements",
        entitlements_str.as_ref(),
        "--sign",
        cfg.sign_identity.as_str(),
        app_dir_str.as_ref(),
    ];
    run_checked(Command::new("codesign").args(sign_args), "codesign bundle")?;
    run_checked(
        Command::new("codesign").args([
            "--verify",
            "--deep",
            "--strict",
            app_dir_str.as_ref(),
        ]),
        "codesign verify",
    )?;

    Ok(app_dir)
}

fn build_target(root: &Path, release: bool, target: Option<&str>) -> Result<PathBuf, String> {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(root)
        .env("MACOSX_DEPLOYMENT_TARGET", DEPLOYMENT_TARGET)
        .args(["build", "-p", "alttab-app", "--bin", BIN_NAME]);
    if release {
        cmd.arg("--release");
    }
    if let Some(t) = target {
        cmd.args(["--target", t]);
    }
    let desc = match target {
        Some(t) => format!("cargo build --target {t}"),
        None => "cargo build native".to_string(),
    };
    run_checked(&mut cmd, &desc)?;

    let profile = if release { "release" } else { "debug" };
    let path = match target {
        Some(t) => root.join("target").join(t).join(profile).join(BIN_NAME),
        None => root.join("target").join(profile).join(BIN_NAME),
    };
    Ok(path)
}

fn copy_bundle_resources(root: &Path, res_dir: &Path) -> Result<(), String> {
    let src_res = root.join("resources");
    for sub in ["icons", "native-illustrations"] {
        let src = src_res.join(sub);
        if src.exists() {
            copy_dir_recursive(&src, &res_dir.join(sub))
                .map_err(|e| format!("copy resource dir {sub}: {e}"))?;
        }
    }

    let l10n_src = src_res.join("l10n");
    let l10n_dest = res_dir.join("l10n");
    fs::create_dir_all(&l10n_dest).map_err(|e| format!("create l10n dir: {e}"))?;
    if l10n_src.exists() {
        for entry in fs::read_dir(&l10n_src).map_err(|e| format!("read l10n dir: {e}"))? {
            let entry = entry.map_err(|e| format!("read l10n entry: {e}"))?;
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("lproj") && path.is_dir() {
                let name = path.file_name().ok_or("invalid lproj filename")?;
                copy_dir_recursive(&path, &l10n_dest.join(name))
                    .map_err(|e| format!("copy lproj {:?}: {e}", name))?;
                // Also copy at Contents/Resources/<lang>.lproj for standard NSBundle lookups
                copy_dir_recursive(&path, &res_dir.join(name))
                    .map_err(|e| format!("copy top-level lproj {:?}: {e}", name))?;
            }
        }
    }

    let font_src = src_res.join("SF-Pro-Text-Regular.otf");
    if font_src.exists() {
        fs::copy(&font_src, res_dir.join("SF-Pro-Text-Regular.otf"))
            .map_err(|e| format!("copy font: {e}"))?;
    }
    let lic_src = root.join("LICENCE.md");
    if lic_src.exists() {
        fs::copy(&lic_src, res_dir.join("LICENCE.md"))
            .map_err(|e| format!("copy LICENCE.md: {e}"))?;
    }
    Ok(())
}

fn build_icns(root: &Path, res_dir: &Path) -> Result<(), String> {
    let png = root.join("resources/icons/app/app.png");
    if !png.exists() {
        return Ok(());
    }
    let iconset = res_dir.join("AppIcon.iconset");
    fs::create_dir_all(&iconset).map_err(|e| format!("create iconset dir: {e}"))?;

    let sizes = [
        (16, "icon_16x16.png"),
        (32, "icon_16x16@2x.png"),
        (32, "icon_32x32.png"),
        (64, "icon_32x32@2x.png"),
        (128, "icon_128x128.png"),
        (256, "icon_128x128@2x.png"),
        (256, "icon_256x256.png"),
        (512, "icon_256x256@2x.png"),
        (512, "icon_512x512.png"),
        (1024, "icon_512x512@2x.png"),
    ];
    let mut ok = true;
    for (px, name) in sizes {
        let out = iconset.join(name);
        let px_str = px.to_string();
        let status = Command::new("sips")
            .args([
                "-z",
                &px_str,
                &px_str,
                png.to_string_lossy().as_ref(),
                "--out",
                out.to_string_lossy().as_ref(),
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if !status.is_ok_and(|s| s.success()) {
            ok = false;
            break;
        }
    }
    if ok {
        let icns_out = res_dir.join("AppIcon.icns");
        let icns_status = Command::new("iconutil")
            .args([
                "-c",
                "icns",
                iconset.to_string_lossy().as_ref(),
                "-o",
                icns_out.to_string_lossy().as_ref(),
            ])
            .status();
        if !icns_status.is_ok_and(|s| s.success()) {
            eprintln!("warning: iconutil failed; falling back to app.png");
        }
    }
    let _ = fs::remove_dir_all(&iconset);
    Ok(())
}

fn write_info_plist(contents_dir: &Path) -> Result<(), String> {
    let ver = env!("CARGO_PKG_VERSION");
    let mut dict = Dictionary::new();
    dict.insert("CFBundleIdentifier".into(), Value::String(BUNDLE_ID.into()));
    dict.insert("CFBundleName".into(), Value::String(APP_DISPLAY_NAME.into()));
    dict.insert(
        "CFBundleDisplayName".into(),
        Value::String(APP_DISPLAY_NAME.into()),
    );
    dict.insert("CFBundleExecutable".into(), Value::String(BIN_NAME.into()));
    dict.insert("CFBundlePackageType".into(), Value::String("APPL".into()));
    dict.insert(
        "CFBundleInfoDictionaryVersion".into(),
        Value::String("6.0".into()),
    );
    dict.insert("CFBundleDevelopmentRegion".into(), Value::String("en".into()));
    dict.insert("CFBundleIconFile".into(), Value::String("AppIcon".into()));
    dict.insert(
        "NSHumanReadableCopyright".into(),
        Value::String("GPL-3.0 licence (Forked from lwouis/alt-tab-macos)".into()),
    );
    dict.insert(
        "LSApplicationCategoryType".into(),
        Value::String("public.app-category.utilities".into()),
    );
    dict.insert("CFBundleShortVersionString".into(), Value::String(ver.into()));
    dict.insert("CFBundleVersion".into(), Value::String(ver.into()));
    dict.insert(
        "LSMinimumSystemVersion".into(),
        Value::String(DEPLOYMENT_TARGET.into()),
    );
    dict.insert("LSUIElement".into(), Value::Boolean(true));
    dict.insert(
        "NSPrincipalClass".into(),
        Value::String("NSApplication".into()),
    );
    dict.insert(
        "NSSupportsAutomaticTermination".into(),
        Value::Boolean(false),
    );
    dict.insert("NSSupportsSuddenTermination".into(), Value::Boolean(false));
    dict.insert("ATSApplicationFontsPath".into(), Value::String(String::new()));

    let mut url_entry = Dictionary::new();
    url_entry.insert("CFBundleTypeRole".into(), Value::String("Viewer".into()));
    url_entry.insert("CFBundleURLName".into(), Value::String(BUNDLE_ID.into()));
    url_entry.insert(
        "CFBundleURLSchemes".into(),
        Value::Array(vec![Value::String(BUNDLE_ID.into())]),
    );
    dict.insert(
        "CFBundleURLTypes".into(),
        Value::Array(vec![Value::Dictionary(url_entry)]),
    );

    let dest = contents_dir.join("Info.plist");
    plist::to_file_xml(&dest, &Value::Dictionary(dict))
        .map_err(|e| format!("write Info.plist: {e}"))?;
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &dst_path)?;
        } else {
            fs::copy(entry.path(), dst_path)?;
        }
    }
    Ok(())
}

fn run_checked(cmd: &mut Command, label: &str) -> Result<(), String> {
    let status = cmd
        .status()
        .map_err(|e| format!("{label} failed to spawn: {e}"))?;
    if !status.success() {
        return Err(format!("{label} exited with status {status}"));
    }
    Ok(())
}
