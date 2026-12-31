<p align="center"><img src="logo.png" width="104" alt=""></p>
<h1 align="center">Rustify</h1>
<p align="center">
  A light Spotify player for Windows, written in Rust.<br>
  <a href="https://github.com/Erkanomv/Rustify/releases/latest"><b>Download</b></a>
</p>

![A playlist in Rustify](docs/playlist.jpg)

Rustify plays your Spotify library in a window that looks like the Spotify app, without a browser running underneath. It draws its own window with Direct2D, which keeps it small:

| | CPU, share of one core | Memory |
|---|---|---|
| Nothing playing | 0% | 57 MB |
| Playing | 5% | 61 MB |
| Playing, new look | 7% | 62 MB |
| Lyrics, word by word | 22% | 69 MB |
| New look, stage with lyrics and moving shapes | 23% | 71 MB |
| Mini player | 2% | 70 MB |

<sub>Measured on one PC with the built-in demo. Soloist, the Spotify program that makes the sound, isn't counted here.</sub>

| | |
|---|---|
| ![Home](docs/home.jpg) | ![An artist page](docs/artist.jpg) |
| ![Search](docs/search.jpg) | ![Settings](docs/settings.jpg) |

## Install

You need Windows 10 or 11 and Spotify Premium.

1. Download `Rustify.exe` from [Releases](https://github.com/Erkanomv/Rustify/releases/latest) and put it in a folder of its own.
2. Run it and click **Log in with Spotify**. The login page opens in your browser, so Rustify never sees your password.
3. Press play on a song. The first time, Rustify walks you through setting up [Soloist](https://developer.spotify.com/personal/documentation/soloist), Spotify's background player. You create a free key on Spotify's site, paste it in, and pick Rustify once in the Spotify app's device list.

If you already use the Spotify app, **Settings > Import from the Spotify app** copies your library, pins, local files and sound settings.

When a new version is out, a banner tells you. You can also let updates install by themselves. Your data stays either way.

> [!WARNING]
> Rustify gets your library, search and Spotify's lyrics through [librespot](https://github.com/librespot-org/librespot), an unofficial library that Spotify doesn't approve. Using it carries some risk for your account.

## Features

### Library and playlists

Pin things, sort them, put them in folders or drag them into your own order. The library can be a list, a compact list or a grid.

You can make, rename and delete playlists, search and sort inside them, and get suggestions for songs that fit. Select several songs with Ctrl, Shift or Ctrl + A to add, save, queue or remove them together, or drag them onto a playlist. Music files from your PC work too, also inside your playlists.

Search finds songs, artists, albums, and other people's playlists and profiles. There's a page for every genre and one for new releases from artists you follow.

Songs show Spotify's own play count, also for small artists. Below 1,000 plays Spotify doesn't give out the exact number.

### Lyrics

The lyrics page fills in word by word if the timing is known, and long pauses get three dots that fill up until the singing starts again. Behind the text is the blurred cover, or the short looping video that some songs have. You can choose the font, weight and size for the lyrics separately from the rest of the app.

### Sound

There's a six-band equalizer with 22 presets, volume levelling, mono, and crossfade that also blends your own files. Quality goes up to Lossless, and the settings show what Spotify is really sending. If 100% isn't loud enough, you can unlock 200%.

### Listening stats

See your minutes, top songs and top artists for each week, updated live. The numbers cover all your devices because they come from Spotify's own log of your plays. That log goes back about two weeks. For anything older, request your [listening history](https://www.spotify.com/account/privacy/) from Spotify and open it in Rustify. While Rustify is open, it also times what plays on your other devices.

### Everything else

- The queue can be reordered by dragging, and it's still there after a restart.
- Next to the current song you get a lyrics preview, the artist, the credits and what's next.
- A mini player stays on top of other windows.
- A sleep timer pauses the music after 15 to 90 minutes.
- You can start a Jam and share its Spotify link, or join a friend's.
- You can follow people and see what they're playing, if Spotify passes it on.
- Account settings show your plan and details, and who can see each of your playlists.
- Songs and artists on a [community list](https://github.com/CennoxX/spotify-ai-blocker) of AI-made music can be blurred until you point at them. This is off by default.
- Closing the window can hide Rustify next to the clock while the music keeps playing. This is off by default too.

Lossless, blending your own files, following people and joining a Jam are new and hardly tested.

Podcasts, full music videos and playing on other devices aren't supported.

## New look (Beta)

At the very bottom of the settings you can switch to a second look with round window corners. Click the cover in its player to open the stage: a large cover with the lyrics or the queue beside it, and shapes that move with the sound.

| | |
|---|---|
| ![A playlist in the new look](docs/new.jpg) | ![The stage](docs/stage.jpg) |

## Keyboard shortcuts

| Keys | |
|---|---|
| Space | Play or pause |
| Ctrl + Left / Right | Previous or next song |
| Ctrl + Up / Down | Volume |
| Ctrl + K | Search |
| Ctrl + S / R | Shuffle or repeat |
| Ctrl + A | Select every song on the page |
| Esc | Clear the selection |
| Ctrl + Plus / Minus / 0 | Zoom |
| Alt + Left / Right | Back or forward |

## Your data

Rustify keeps everything in the `data` folder next to `Rustify.exe`: your login, Soloist and its key, pictures, recently played songs and listening stats. The login is encrypted for your Windows account.

Besides Spotify, Rustify asks these services:

| Service | What for | What it's sent |
|---|---|---|
| [LRCLIB](https://lrclib.net), NetEase, Kugou | Lyrics | The song's title, artist and length, and for LRCLIB the album |
| [MusicBrainz](https://musicbrainz.org), [TheAudioDB](https://www.theaudiodb.com) | Artist pictures that Spotify doesn't have | The artist you open |
| [spotify-ai-blocker](https://github.com/CennoxX/spotify-ai-blocker) | The list of AI artists | Nothing. If you switch the blur on, Rustify downloads the whole list once a day and compares it on your PC. The list can be wrong or miss some. |
| GitHub | New versions of Rustify | Nothing |

None of them learn anything about your Spotify account.

## Build it yourself

Install [Rust](https://rustup.rs) with the Visual Studio C++ tools, then run `build.ps1`. To look around without an account, start `Rustify.exe --demo`, which opens a made-up library.

## Credits

Rustify isn't made by Spotify or affiliated with it. The sound comes from Spotify's official Soloist, which Rustify downloads from Spotify during setup and keeps up to date. Covers and artist pictures in the screenshots belong to their owners.

The font is [Figtree](https://github.com/erikdkennedy/figtree) (SIL Open Font License, see `assets`). The AI artist list is under the MIT license.
