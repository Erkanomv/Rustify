<p align="center"><img src="logo.png" width="96" alt=""></p>
<h1 align="center">Rustify</h1>
<p align="center">A light Spotify player for Windows, written in Rust.</p>

Rustify works the way Spotify's desktop app does, but draws everything itself with Direct2D instead of running a browser.

## Use it

1. You need Spotify Premium and Windows 10 or 11.
2. Run `Rustify.exe` and click **Log in with Spotify**. Spotify's own login page opens in your browser, so Rustify never sees your password.
3. Press play on a song. The first time, Rustify helps you set up [Soloist](https://developer.spotify.com/personal/documentation/soloist), Spotify's own background player, which makes the sound. You create a free key for it on Spotify's site, paste it in, and pick Rustify once in the Spotify app's device list.

Everything it keeps (login, Soloist and its key, pictures, recently played songs) sits in the `data` folder next to `Rustify.exe`. The login is encrypted for your Windows account.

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

Rustify isn't made by or affiliated with Spotify. The sound comes from Spotify's official Soloist, which Rustify downloads from Spotify during setup and keeps up to date. Your library, search and lyrics come through [librespot](https://github.com/librespot-org/librespot), an unofficial library. Spotify doesn't approve it, so using it carries some risk for your account.

Lyrics come from Spotify and [LRCLIB](https://lrclib.net). The font is [Figtree](https://github.com/erikdkennedy/figtree) (SIL Open Font License, see `assets`).
