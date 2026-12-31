//! Tells the tests whether a private session bus can be started here, and lets
//! the Windows program start without the window toolkit.

use std::env;

/// The libraries of the window toolkit that the program calls. They are loaded
/// when the window is first opened, as most of the time only the tray icon is
/// used. GLib and GObject are not among them: the program also reads data of
/// GObject, which Windows cannot load later.
const LOADED_LATER: [&str; 8] = [
    "gtk-4-1.dll",
    "gio-2.0-0.dll",
    "gdk_pixbuf-2.0-0.dll",
    "graphene-1.0-0.dll",
    "pango-1.0-0.dll",
    "pangocairo-1.0-0.dll",
    "cairo-2.dll",
    "cairo-gobject-2.dll",
];

fn main() {
    println!("cargo::rustc-check-cfg=cfg(dbus_daemon)");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=PATH");

    let installed = env::var_os("PATH")
        .is_some_and(|path| env::split_paths(&path).any(|dir| dir.join("dbus-daemon").is_file()));
    if installed {
        println!("cargo::rustc-cfg=dbus_daemon");
    }

    let target = |name: &str| env::var(format!("CARGO_CFG_TARGET_{name}"));
    if target("OS").as_deref() == Ok("windows") && target("ENV").as_deref() == Ok("msvc") {
        load_later();
    }
}

fn load_later() {
    for library in LOADED_LATER {
        println!("cargo::rustc-link-arg-bins=/DELAYLOAD:{library}");
    }
    // One that is not called at all is no problem.
    println!("cargo::rustc-link-arg-bins=/IGNORE:4199");
    println!("cargo::rustc-link-arg-bins=delayimp.lib");
}
