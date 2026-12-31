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
| Nothing playing | 0% | 57 MB |
| Playing | 5% | 61 MB |
| Playing, new look | 7% | 62 MB |
| Lyrics, word by word | 22% | 69 MB |
| New look, stage with lyrics and moving shapes | 23% | 71 MB |
| Mini player | 2% | 70 MB |

<sub>Measured on one PC with the built-in demo. Soloist, the player that makes the sound, comes on top.</sub>

## A look around

| | |
|---|---|
| ![Home](docs/home.jpg) | ![An artist page](docs/artist.jpg) |
| **Home** with your playlists and what Spotify suggests | **Artists** with play counts, monthly listeners and wide pictures |
| ![Search](docs/search.jpg) | ![Settings](docs/settings.jpg) |
| **Search** for songs, artists, albums and playlists | **Settings** with an equalizer you draw, and your own files |

### New look (Beta)

A second look you can try, at the very bottom of the settings. The window has round corners, and clicking the cover in the player opens the stage: a large cover with the lyrics or the queue beside it, and shapes that move with the sound.

| | |
|---|---|
| ![A playlist in the new look](docs/new.jpg) | ![The stage](docs/stage.jpg) |

## Get started

You need Spotify Premium and Windows 10 or 11.

1. Download `Rustify.exe` from [Releases](https://github.com/Erkanomv/Rustify/releases/latest) and put it in a folder of its own.
2. Run it and click **Log in with Spotify**. Spotify's own login page opens in your browser, so Rustify never sees your password.
3. Press play on a song. The first time, Rustify helps you set up [Soloist](https://developer.spotify.com/personal/documentation/soloist), Spotify's background player. You create a free key on Spotify's site, paste it in, and pick Rustify once in the Spotify app's device list.

Coming from the Spotify app? **Settings > Import from the Spotify app** brings over your library, pins, local files and sound settings.

## What it does

- **Library:** pins, sorting, folders, your own order by dragging, and list, compact or grid view
- **Finding music:** search for songs, artists, albums, anyone's playlists and profiles, a page for every genre, and new releases from artists you follow
- **Playlists:** make, rename and delete them, add or remove songs, search inside them, sort them, and get songs recommended that fit
- **Several songs at once:** choose them with Ctrl, Shift or Ctrl + A, then add, save, queue or remove them, or drag them onto a playlist
- **Queue:** reorder it by dragging or clear it. It's still there after a restart
- **Lyrics:** a full page that fills in word by word where the timing is known, over the blurred cover or the short looping video some songs have
- **Fonts:** any font on your PC, with its own font, weight and size for the lyrics
- **AI-made music:** if you switch it on, songs and artists from a [community list](https://github.com/CennoxX/spotify-ai-blocker) are blurred until you point at them
- **Sleep timer:** pauses the music after 15 to 90 minutes
- **Beside the song:** a lyrics preview, the artist, the credits and what plays next
- **Mini player:** a small window that stays on top
- **Listening stats:** minutes, top songs and top artists for each week. They're live and count every device, from Spotify's own log of your plays, which goes back about two weeks. While Rustify is open it also times what plays on your other devices. For older weeks, open the [listening history](https://www.spotify.com/account/privacy/) Spotify sends you.
- **Friend activity:** what the people you follow play, if Spotify passes it on
- **Sound:** a six-band equalizer with 22 presets, volume levelling, mono, crossfade that also blends your own files, a choice of quality up to Lossless, and volume up to 200% if you switch it on
- **Account:** your plan and details, and who can see each of your playlists
- **People:** open someone's profile and follow them
- **Closing:** if you switch it on, the X hides Rustify next to the clock and the music goes on
- **Local files:** music from your PC, also inside your playlists
- **Jam:** start one and share its Spotify link, or join a friend's
- **Updates:** a banner tells you about a new version, or it installs by itself if you switch that on. Your data stays

Lossless, blending your own files, following people and joining a Jam are new and hardly tested. The settings show the quality Spotify really sends.

**Not included:** podcasts, full music videos, and playing on other devices.

## Keys

| Keys | |
|---|---|
| Space | Play or pause |
| Ctrl + Left / Right | Previous or next song |
| Ctrl + Up / Down | Volume |
| Ctrl + K | Search |
| Ctrl + S / R | Shuffle or repeat |
| Ctrl + A | Choose every song on the page |
| Esc | Choose none |
| Ctrl + Plus / Minus / 0 | Zoom |
| Alt + Left / Right | Back or forward |

## Build it

Install [Rust](https://rustup.rs) with the Visual Studio C++ tools, then run `build.ps1`. `Rustify.exe --demo` opens it with a made-up library and no account.

## Good to know

- Rustify isn't made by or affiliated with Spotify. Covers and artist pictures in the screenshots belong to their owners.
- The sound comes from Spotify's official Soloist, which Rustify downloads from Spotify during setup and keeps up to date. Your library, search and lyrics come through [librespot](https://github.com/librespot-org/librespot), an unofficial library. Spotify doesn't approve it, so using it carries some risk for your account.
- Everything Rustify keeps (login, Soloist and its key, pictures, recently played songs, listening stats) sits in the `data` folder next to `Rustify.exe`. The login is encrypted for your Windows account.
- Lyrics come from Spotify, [LRCLIB](https://lrclib.net), NetEase and Kugou. The last three are asked with the song's title, artist and length.
- Play counts are Spotify's own public totals. Below 1,000 Spotify gives no exact number.
- Artist pictures that Spotify doesn't have come from [TheAudioDB](https://www.theaudiodb.com) through [MusicBrainz](https://musicbrainz.org). They are asked about the artist you open and learn nothing about your account.
- The list of AI artists is [spotify-ai-blocker](https://github.com/CennoxX/spotify-ai-blocker) (MIT). Rustify downloads the whole list once a day and compares it on your PC. It can be wrong or miss some.
- The font is [Figtree](https://github.com/erikdkennedy/figtree) (SIL Open Font License, see `assets`).
