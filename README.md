<p align="center"><img src="logo.png" width="104" alt=""></p>
<h1 align="center">Rustify</h1>
<p align="center">
  A light Spotify player for Windows, written in Rust.<br>
  <a href="https://github.com/Erkanomv/Rustify/releases/latest"><b>Download</b></a>
</p>

![A playlist in Rustify](docs/playlist.jpg)

Rustify plays your Spotify library and draws its window itself with Direct2D, so there is no browser running underneath.

| | CPU, share of one core | Memory |
|---|---|---|
| Nothing playing | 0% | 54 MB |
| Playing | 4% | 60 MB |
| Lyrics, word by word | 20% | 61 MB |
| Mini player | under 1% | 63 MB |

<sub>Measured on one PC with the built-in demo. Soloist, the player that makes the sound, comes on top.</sub>

## A look around

| | |
|---|---|
| ![Home](docs/home.jpg) | ![An artist page](docs/artist.jpg) |
| **Home** with your playlists and what Spotify suggests | **Artists** with play counts, monthly listeners and wide pictures |
| ![Search](docs/search.jpg) | ![Settings](docs/settings.jpg) |
| **Search** for songs, artists, albums and playlists | **Settings** with an equalizer you draw, and your own files |

## Get started

You need Spotify Premium and Windows 10 or 11.

1. Download `Rustify.exe` from [Releases](https://github.com/Erkanomv/Rustify/releases/latest) and put it in a folder of its own.
2. Run it and click **Log in with Spotify**. Spotify's own login page opens in your browser, so Rustify never sees your password.
3. Press play on a song. The first time, Rustify helps you set up [Soloist](https://developer.spotify.com/personal/documentation/soloist), Spotify's background player. You create a free key on Spotify's site, paste it in, and pick Rustify once in the Spotify app's device list.

Coming from the Spotify app? **Settings > Import from the Spotify app** brings over your library, pins, local files and sound settings.

## What it does

- **Library:** pins, sorting, your own order by dragging, and list, compact or grid view
- **Playlists:** make, rename and delete them, add or remove songs, search inside them and sort them
- **Lyrics:** a full page that fills in word by word where the timing is known
- **Beside the song:** a lyrics preview, the artist, the credits and what plays next
- **Mini player:** a small window that stays on top
- **Listening stats:** minutes, top songs and top artists for each week. Open the [listening history](https://www.spotify.com/account/privacy/) Spotify sends you, and past weeks use Spotify's own log. Add a free Client ID of your own, and plays from your phone and other devices count too, about a minute after each song. Without it, Rustify counts what it plays
- **Friend activity:** what the people you follow play, if Spotify passes it on
- **Sound:** a six-band equalizer with presets, volume levelling and crossfade
- **Local files:** music from your PC, also inside your playlists
- **Jam:** start one and share its Spotify link, or join a friend's
- **Updates:** a banner tells you about a new version, or it installs by itself if you switch that on. Your data stays

Crossfade and joining a Jam are new and hardly tested.

**Not included:** podcasts, music videos, playing on other devices, lossless audio and playlist folders.

## Keys

| Keys | |
|---|---|
| Space | Play or pause |
| Ctrl + Left / Right | Previous or next song |
| Ctrl + Up / Down | Volume |
| Ctrl + K | Search |
| Ctrl + S / R | Shuffle or repeat |
| Ctrl + Plus / Minus / 0 | Zoom |
| Alt + Left / Right | Back or forward |

## Build it

Install [Rust](https://rustup.rs) with the Visual Studio C++ tools, then run `build.ps1`. `Rustify.exe --demo` opens it with a made-up library and no account.

## Good to know

- Rustify isn't made by or affiliated with Spotify. Covers and artist pictures in the screenshots belong to their owners.
- The sound comes from Spotify's official Soloist, which Rustify downloads from Spotify during setup and keeps up to date. Your library, search and lyrics come through [librespot](https://github.com/librespot-org/librespot), an unofficial library. Spotify doesn't approve it, so using it carries some risk for your account.
- Everything Rustify keeps (login, Soloist and its key, pictures, recently played songs, listening stats) sits in the `data` folder next to `Rustify.exe`. The login is encrypted for your Windows account.
- Lyrics come from Spotify, [LRCLIB](https://lrclib.net) and NetEase. Play counts come from [kworb.net](https://kworb.net), and artist pictures that Spotify doesn't have from [TheAudioDB](https://www.theaudiodb.com) through [MusicBrainz](https://musicbrainz.org). Those three are asked about the artist you open and learn nothing about your account.
- The font is [Figtree](https://github.com/erikdkennedy/figtree) (SIL Open Font License, see `assets`).
