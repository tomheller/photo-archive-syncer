use std::process::Command;

fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
}

fn main() {
    // Build info shown in Settings: which commit this binary came from, and when it was built.
    let commit = run("git", &["rev-parse", "--short=8", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let dirty = run("git", &["status", "--porcelain", "--untracked-files=no"]).is_some();
    let branch = run("git", &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
    let built = run("date", &["-u", "+%Y-%m-%dT%H:%M:%SZ"]).unwrap_or_default();
    println!("cargo:rustc-env=PAS_GIT_COMMIT={commit}");
    println!("cargo:rustc-env=PAS_GIT_DIRTY={dirty}");
    println!("cargo:rustc-env=PAS_GIT_BRANCH={branch}");
    println!("cargo:rustc-env=PAS_BUILD_DATE={built}");
    println!("cargo:rustc-env=PAS_PROFILE={}", std::env::var("PROFILE").unwrap_or_default());
    // Re-stamp when the checked-out commit changes (not on every edit, so `tauri dev` is not rebuilt for nothing).
    println!("cargo:rerun-if-changed=../.git/HEAD");
    println!("cargo:rerun-if-changed=../.git/refs/heads");
    tauri_build::build()
}
