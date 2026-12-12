use std::{env, path::Path, process::Command};

fn output(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8(output.stdout).ok()?;
    Some(value.trim().to_owned())
}

fn set_metadata(key: &str, fallback: impl FnOnce() -> Option<String>) {
    println!("cargo:rerun-if-env-changed={key}");
    let value = env::var(key)
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(fallback);
    println!(
        "cargo:rustc-env={key}={}",
        value.as_deref().unwrap_or("unknown")
    );
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let checkout = Path::new(".git").exists();
    if Path::new(".git").is_file() {
        println!("cargo:rerun-if-changed=.git");
    }
    if checkout {
        let branch = output("git", &["symbolic-ref", "-q", "HEAD"]);
        for name in ["HEAD", "packed-refs"].into_iter().chain(branch.as_deref()) {
            if let Some(path) = output("git", &["rev-parse", "--git-path", name])
                && Path::new(&path).is_file()
            {
                println!("cargo:rerun-if-changed={path}");
            }
        }
    }

    set_metadata("UNIFORK_BUILD_COMMIT", || {
        checkout
            .then(|| output("git", &["rev-parse", "--short=7", "HEAD"]))
            .flatten()
    });
    set_metadata("UNIFORK_BUILD_DATE", || {
        checkout
            .then(|| output("date", &["-u", "+%Y-%m-%d"]))
            .flatten()
    });
    let target = env::var("TARGET").expect("Cargo provides the target triple");
    println!("cargo:rustc-env=UNIFORK_BUILD_TARGET={target}");
}
