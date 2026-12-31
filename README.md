<p align="center"><img src="logo.png" width="104" alt=""></p>
<h1 align="center">Rustify</h1>
<p align="center">
  A light Spotify player for Windows, written in Rust.<br>
  <a href="https://github.com/Erkanomv/Rustify/releases/latest"><b>Download</b></a>
</p>

![A playlist in Rustify](docs/playlist.jpg)

Rustify plays your Spotify library in a window that looks like the Spotify app, without a browser running underneath. While music plays it uses about 5% of one CPU core and 60 MB of memory. With word-by-word lyrics on screen it's about 22% and 70 MB.

<sub>Measured on one PC with the built-in demo. Soloist, the Spotify program that makes the sound, isn't counted.</sub>

| | |
|---|---|
| ![Home](docs/home.jpg) | ![An artist page](docs/artist.jpg) |
| ![Search](docs/search.jpg) | ![Settings](docs/settings.jpg) |

## Install

You need Windows 10 or 11 and Spotify Premium.

1. Download `Rustify.exe` from [Releases](https://github.com/Erkanomv/Rustify/releases/latest) and put it in a folder of its own.
2. Run it and click **Log in with Spotify**. The login page opens in your browser, so Rustify never sees your password.
3. Press play. The first time, Rustify walks you through setting up [Soloist](https://developer.spotify.com/personal/documentation/soloist), Spotify's background player, with a free key from Spotify's site.

**Settings > Import from the Spotify app** copies your library, pins, local files and sound settings. When a new version is out, a banner tells you.

> [!WARNING]
> Rustify gets your library, search and Spotify's lyrics through [librespot](https://github.com/librespot-org/librespot), an unofficial library that Spotify doesn't approve. Using it carries some risk for your account.

## Features

- Playlists you can edit, sort, search and put in folders, including music files from your PC
- Spotify's own play counts, also for small artists (below 1,000 it doesn't give out the number)
- Lyrics that fill in word by word when the timing is known, over the blurred cover or the short looping video some songs have. You choose the font, size and amount of blur.
- A six-band equalizer, volume levelling, crossfade, quality up to Lossless and volume up to 200%
- Listening stats for each week, taken from Spotify's log of your plays on all devices. The log goes back about two weeks. For older weeks, open your [listening history](https://www.spotify.com/account/privacy/) from Spotify in Rustify.
- Jams, friend activity, a sleep timer, and a mini player that stays on top
- Songs and artists on a [community list](https://github.com/CennoxX/spotify-ai-blocker) of AI-made music are blurred until you point at them. The list can be wrong or miss some, and you can switch this off.

Lossless, crossfade with your own files, following people and joining a Jam are hardly tested. Podcasts, full music videos and playing on other devices aren't supported.

## New look (Beta)

At the very bottom of the settings you can switch to a second look. Click the cover in its player for a large view with the lyrics or the queue, and shapes that move with the sound.

| | |
|---|---|
| ![A playlist in the new look](docs/new.jpg) | ![The large view](docs/stage.jpg) |

## Your data

Everything stays in the `data` folder next to `Rustify.exe`, and the login is encrypted for your Windows account. Besides Spotify, Rustify asks these services, and none of them learn anything about your account:

| Service | What for | What it's sent |
|---|---|---|
| [LRCLIB](https://lrclib.net), NetEase, Kugou | Lyrics | The song's title, artist and length, and for LRCLIB the album |
| [MusicBrainz](https://musicbrainz.org), [TheAudioDB](https://www.theaudiodb.com) | Artist pictures that Spotify doesn't have | The artist you open |
| GitHub | New versions, and the list of AI artists once a day unless you switch the blur off | Nothing |

## Build it yourself

Install [Rust](https://rustup.rs) with the Visual Studio C++ tools, then run `build.ps1`. `Rustify.exe --demo` opens a made-up library, so you can look around without an account. All keyboard shortcuts are listed in the settings.

## Credits

Rustify isn't made by Spotify or affiliated with it. The sound comes from Spotify's official Soloist, which Rustify downloads from Spotify. Covers and artist pictures in the screenshots belong to their owners.

The fonts are under the SIL Open Font License (see `assets`): [Figtree](https://github.com/erikdkennedy/figtree), Outfit, Work Sans, Instrument Sans, Bricolage Grotesque and Lora. The AI artist list is under the MIT license.
