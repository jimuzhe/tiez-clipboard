<div align="center">

<a href="https://tiezapp.com/"><img src="docs/images/readme/hero-en.webp" alt="TieZ: copy once, find it anytime" width="100%" /></a>

<br>

**English** · [简体中文](./README.zh-CN.md)

[![Stars](https://img.shields.io/github/stars/jimuzhe/tiez-clipboard?style=flat-square&label=Stars&color=2f7cf6)](https://github.com/jimuzhe/tiez-clipboard) [![Downloads](https://img.shields.io/github/downloads/jimuzhe/tiez-clipboard/total?style=flat-square&label=Downloads&color=2f7cf6)](https://github.com/jimuzhe/tiez-clipboard/releases) [![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20macOS%20%7C%20Android%20%7C%20iOS-2f7cf6?style=flat-square)](https://tiezapp.com/#downloads) [![License](https://img.shields.io/badge/License-GPL--3.0-2f7cf6?style=flat-square)](LICENSE)

<a href="https://trendshift.io/repositories/43843"><img src="https://trendshift.io/api/badge/repositories/43843" alt="GitHub Trending #16 Repository Of The Day" width="220" /></a>

### [Download TieZ](https://tiezapp.com/#downloads) &nbsp;·&nbsp; [Docs](https://tiezapp.com/docs/en/) &nbsp;·&nbsp; [Changelog](https://tiezapp.com/docs/en/changelog/)

</div>

<br>

## Why TieZ

Your system clipboard remembers one thing. TieZ keeps everything you copy and brings it back with one hotkey.

<table>
<tr>
<td width="33%" valign="top">

**One hotkey away**

Press <kbd>Alt</kbd> / <kbd>Option</kbd> + <kbd>C</kbd>, type a keyword, hit Enter to paste. On Windows it can take over <kbd>Win</kbd> + <kbd>V</kbd>.

</td>
<td width="33%" valign="top">

**See it before you paste**

Widen the window for a list on the left and details on the right: tables, images, code, and video covers.

</td>
<td width="33%" valign="top">

**Easy to organize**

Pin what you reuse, add colored tags and notes. Pinned and tagged items are never cleaned up automatically.

</td>
</tr>
<tr>
<td width="33%" valign="top">

**Paste in sequence**

Copy several items, then paste them one by one in the same order. No more switching windows to fill in a form.

</td>
<td width="33%" valign="top">

**Your data stays yours**

History is stored on your computer, with no account needed. If you want sync, use your own WebDAV server.

</td>
<td width="33%" valign="top">

**Works with your phone**

Sync history, send files both ways, and get SMS verification codes on your computer.

</td>
</tr>
</table>

<br>

## Eight themes, light and dark

<img src="docs/images/readme/themes-en.webp" alt="System, Frosted, Paper, Sticky, Retro, Terminal, Receipt, Ink" width="100%" />

You can also pick an accent color, set a background image, or import a theme package.

<br>

## Send between computer and phone

<img src="docs/images/readme/sync-en.webp" alt="Text and files sent between a computer and a phone after scanning a QR code" width="100%" />

Open LAN File Transfer and scan the QR code with your phone to send text, images, and files both ways. No app? Your phone browser works too.

<br>

## TieZ on your phone

<a href="https://github.com/jimuzhe/tiez-mobile"><img src="docs/images/readme/mobile-en.webp" alt="TieZ Mobile" width="100%" /></a>

Switch to the TieZ keyboard in any text field and tap to insert what you copied on your computer. On Android, install the APK. The iOS version is not on the App Store yet and has to be signed by yourself.

[About the mobile app](https://tiezapp.com/mobile) &nbsp;·&nbsp; [Mobile source code](https://github.com/jimuzhe/tiez-mobile)

<br>

## More features

| Feature | What it does |
| :--- | :--- |
| **Pin to desktop** | Keep an image on your desktop; scroll to zoom, <kbd>Shift</kbd> + scroll to change opacity |
| **Keep formatting** | Turn it on in settings, then click to paste with formatting or right-click for plain text |
| **Hide sensitive content** | Mask phone numbers, ID numbers, emails, and keys in previews, with your own rules if you like |
| **Per-app rules** | Ignore an app, or clean up what you copy from it |
| **AI assistant** | Translate, answer, and draft replies with your own API key or a local Ollama |
| **Edge docking** | The window hides at the screen edge and opens when you move the mouse there |
| **Import** | Bring your history over from Ditto (Windows) or Maccy (macOS) |

See the [docs](https://tiezapp.com/docs/en/) for everything else.

<br>

## Install

| Platform | Requirements | Package |
| :--- | :--- | :--- |
| **Windows** | Windows 10 / 11, x64 | Installer / portable |
| **macOS** | macOS 10.13+ | `.dmg` for Apple silicon or Intel |
| **Android** | Android 7.0+ | `.apk` |

Download from **[tiezapp.com](https://tiezapp.com/#downloads)**. Older versions and betas are on [Releases](https://github.com/jimuzhe/tiez-clipboard/releases).

<details>
<summary><b>macOS tips</b></summary>
<br>

1. Open the `.dmg`, drag **TieZ** into Applications, and open it from there. Launch at login and updates do not work when it runs from the disk image.
2. To let TieZ paste for you, turn it on in System Settings → Privacy & Security → Accessibility when asked.

If it does not open or the permission has no effect, see the [installation guide](https://tiezapp.com/docs/en/installation/).

</details>

<br>

## Development

TieZ is built with Tauri 2, Rust, React, and TypeScript. You need Node.js 20 and Rust.

```bash
npm ci
npm run tauri:dev
```

Run `npm test` and `npm run lint` before you send a pull request. For releases, see [docs/RELEASES.md](docs/RELEASES.md). Found a bug or have an idea? Open an [issue](https://github.com/jimuzhe/tiez-clipboard/issues).

<br>

## Support TieZ

TieZ is free and open source. If it saves you time, a star or a small donation helps a lot. [Sponsors](https://tiezapp.com/sponsors)

<details>
<summary><b>WeChat · Alipay · QQ group</b></summary>
<br>
<table>
<tr>
<td align="center"><img src="docs/images/wx.jpeg" alt="WeChat donation code" height="200" /><br>WeChat</td>
<td align="center"><img src="docs/images/zfb.jpeg" alt="Alipay donation code" height="200" /><br>Alipay</td>
<td align="center"><img src="docs/images/qq.jpeg" alt="QQ group code" height="200" /><br>QQ group</td>
</tr>
</table>
</details>

<br>

<div align="center">

<a href="https://star-history.com/#jimuzhe/tiez-clipboard&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=jimuzhe/tiez-clipboard&type=Date&theme=dark" />
    <img src="https://api.star-history.com/svg?repos=jimuzhe/tiez-clipboard&type=Date" alt="Star history" width="640" />
  </picture>
</a>

[GPL-3.0](LICENSE) © TieZ

</div>
