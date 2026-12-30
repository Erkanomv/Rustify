<p align="center"><img src="logo.png" width="96" alt=""></p>
<h1 align="center">Rustify</h1>
<p align="center">A light Spotify player for Windows, written in Rust.</p>

Rustify looks and works like Spotify's desktop app, but draws everything itself with Direct2D instead of running a browser.

## Use it

1. You need Spotify Premium and Windows 10 or 11.
2. Run `Rustify.exe` and click **Log in with Spotify**. Spotify's own login page opens in your browser, so Rustify never sees your password.

Everything it keeps (login, pictures, recently played songs) sits in the `data` folder next to `Rustify.exe`. The login is encrypted for your Windows account.

| Keys | |
|---|---|
| Space | Play or pause |
| Ctrl + Left / Right | Previous or next song |
| Ctrl + Up / Down | Volume |
| Ctrl + K | Search |
| Ctrl + S / R | Shuffle or repeat |
| Ctrl + Plus / Minus / 0 | Zoom |
| Alt + Left / Right | Back or forward |

`Rustify.exe --demo` opens it with a made-up library and no account.

## Not included

Podcasts, music videos, other devices (Spotify Connect), friend activity, lossless audio, play counts, and creating or editing playlists.

## Build it

Install [Rust](https://rustup.rs) with the Visual Studio C++ tools, then run `build.ps1`.

## Good to know

Rustify isn't made by or affiliated with Spotify. It plays through [librespot](https://github.com/librespot-org/librespot), an unofficial library. Spotify's terms don't allow unofficial players, so using it carries some risk for your account.

Lyrics come from Spotify and [LRCLIB](https://lrclib.net). The font is [Figtree](https://github.com/erikdkennedy/figtree) (SIL Open Font License, see `assets`).
