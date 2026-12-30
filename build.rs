//! Tells the tests whether a private session bus can be started here.

use std::env;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(dbus_daemon)");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=PATH");

    let installed = env::var_os("PATH")
        .is_some_and(|path| env::split_paths(&path).any(|dir| dir.join("dbus-daemon").is_file()));
    if installed {
        println!("cargo::rustc-cfg=dbus_daemon");
    }
}
