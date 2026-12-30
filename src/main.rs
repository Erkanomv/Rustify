#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
mod backend;
mod demo;
mod gfx;
mod icons;
mod model;
mod player;
mod smtc;
mod sound;
mod ui;
mod views;
mod words;
mod window;

fn main() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = if args.iter().any(|a| a == "--shot") { window::shot(&args) } else { window::run(args.iter().any(|a| a == "--demo"), args.iter().any(|a| a == "--away")) };
    if let Err(e) = r {
        window::fail(&format!("Rustify couldn't start.\n\n{e}"));
    }
}
