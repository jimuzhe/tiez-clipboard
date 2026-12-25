<div align="center">

<a href="https://tiezapp.com/zh/"><img src="docs/images/readme/hero-zh.webp" alt="TieZ：复制过的，随时找回" width="100%" /></a>

<br>

**简体中文** · [English](./README.md)

[![Stars](https://img.shields.io/github/stars/jimuzhe/tiez-clipboard?style=flat-square&label=Stars&color=2f7cf6)](https://github.com/jimuzhe/tiez-clipboard) [![Downloads](https://img.shields.io/github/downloads/jimuzhe/tiez-clipboard/total?style=flat-square&label=下载量&color=2f7cf6)](https://github.com/jimuzhe/tiez-clipboard/releases) [![Platform](https://img.shields.io/badge/平台-Windows%20%7C%20macOS%20%7C%20Android%20%7C%20iOS-2f7cf6?style=flat-square)](https://tiezapp.com/zh/#downloads) [![License](https://img.shields.io/badge/许可证-GPL--3.0-2f7cf6?style=flat-square)](LICENSE)

<a href="https://trendshift.io/repositories/43843"><img src="https://trendshift.io/api/badge/repositories/43843" alt="GitHub Trending #16 Repository Of The Day" width="220" /></a>

### [下载 TieZ](https://tiezapp.com/zh/#downloads) &nbsp;·&nbsp; [使用文档](https://tiezapp.com/docs/) &nbsp;·&nbsp; [更新日志](https://tiezapp.com/docs/changelog/)

</div>

<br>

## 为什么用 TieZ

系统剪贴板只记得最后一条。TieZ 把复制过的都留下来，按一下快捷键就能找到、贴出去。

<table>
<tr>
<td width="33%" valign="top">

**一键呼出**

<kbd>Alt</kbd> / <kbd>Option</kbd> + <kbd>C</kbd> 打开，输入关键词，回车粘贴。Windows 还能接管 <kbd>Win</kbd> + <kbd>V</kbd>。

</td>
<td width="33%" valign="top">

**看得清楚**

拉宽窗口，左边是列表，右边是详情。表格、图片、代码、视频封面都能直接看。

</td>
<td width="33%" valign="top">

**好整理**

固定常用内容，加彩色标签，写备注。固定的和带标签的不会被自动清理。

</td>
</tr>
<tr>
<td width="33%" valign="top">

**批量粘贴**

连续复制几条，再按顺序一条条贴出来。填表格不用来回切窗口。

</td>
<td width="33%" valign="top">

**数据在你手里**

记录保存在本机，不用注册账号。要同步，就用你自己的 WebDAV。

</td>
<td width="33%" valign="top">

**和手机打通**

同步历史、互传文件，手机收到的短信验证码可以直接发到电脑。

</td>
</tr>
</table>

<br>

## 八套主题，浅色深色都好看

<img src="docs/images/readme/themes-zh.webp" alt="系统、磨砂、纸张、便签、复古、终端、票据、水墨" width="100%" />

还可以自选强调色、换背景图、导入主题包。

<br>

## 电脑手机互传

<img src="docs/images/readme/sync-zh.webp" alt="扫码后电脑和手机互传文字与文件" width="100%" />

打开「局域网互传」，用手机扫一下二维码，文字、图片和文件就能双向发送。没装 App 也可以，用手机浏览器打开就行。

<br>

## 手机也有 TieZ

<a href="https://github.com/jimuzhe/tiez-mobile"><img src="docs/images/readme/mobile-zh.webp" alt="TieZ 移动端" width="100%" /></a>

在手机的输入框里切到 TieZ 键盘，点一下就能贴出电脑上复制的内容。Android 直接安装 APK；iOS 尚未上架 App Store，目前需要自行签名安装。

[了解移动端](https://tiezapp.com/zh/mobile) &nbsp;·&nbsp; [移动端源码](https://github.com/jimuzhe/tiez-mobile)

<br>

## 更多功能

| 功能 | 说明 |
| :--- | :--- |
| **桌面贴图** | 把图片钉在桌面上，滚轮缩放，<kbd>Shift</kbd> + 滚轮调透明度 |
| **保留格式** | 在设置里打开后，单击粘贴带格式的内容，右键粘贴纯文本 |
| **隐藏敏感内容** | 预览时遮住手机号、身份证号、邮箱、密钥等，可自定义规则 |
| **按应用设规则** | 不记录某个应用，或自动清理从它复制的内容 |
| **AI 助手** | 翻译、解答、写回复，使用你自己的 API Key，也支持本机 Ollama |
| **贴边收起** | 窗口收进屏幕边缘，鼠标移过去再展开 |
| **搬家方便** | 导入 Ditto（Windows）和 Maccy（macOS）的历史记录 |

完整说明见 [使用文档](https://tiezapp.com/docs/)。

<br>

## 安装

| 平台 | 要求 | 安装包 |
| :--- | :--- | :--- |
| **Windows** | Windows 10 / 11, x64 | 安装版 / 便携版 |
| **macOS** | macOS 10.13+ | `.dmg`，分 Apple 芯片和 Intel |
| **Android** | Android 7.0+ | `.apk` |

从 **[tiezapp.com](https://tiezapp.com/zh/#downloads)** 下载。历史版本和测试版在 [Releases](https://github.com/jimuzhe/tiez-clipboard/releases)。

<details>
<summary><b>macOS 安装提示</b></summary>
<br>

1. 打开 `.dmg`，把 **TieZ** 拖进「应用程序」，再从「应用程序」打开。直接在安装镜像里运行，开机启动和自动更新都用不了。
2. 需要自动粘贴时，按提示在「系统设置 → 隐私与安全性 → 辅助功能」中打开 TieZ。

打不开或权限不生效，见 [安装指南](https://tiezapp.com/docs/installation/)。

</details>

<br>

## 参与开发

TieZ 使用 Tauri 2、Rust、React 和 TypeScript。需要先装好 Node.js 20 和 Rust。

```bash
npm ci
npm run tauri:dev
```

提交前请运行 `npm test` 和 `npm run lint`。发布流程见 [docs/RELEASES.md](docs/RELEASES.md)。发现问题或有想法，欢迎提 [Issue](https://github.com/jimuzhe/tiez-clipboard/issues)。

<br>

## 支持 TieZ

TieZ 免费开源。如果它帮你省了时间，点个 Star 或请作者喝杯可乐都很好。 [赞助名单](https://tiezapp.com/zh/sponsors)

<details>
<summary><b>微信 · 支付宝 · QQ 群</b></summary>
<br>
<table>
<tr>
<td align="center"><img src="docs/images/wx.jpeg" alt="微信收款码" height="200" /><br>微信</td>
<td align="center"><img src="docs/images/zfb.jpeg" alt="支付宝收款码" height="200" /><br>支付宝</td>
<td align="center"><img src="docs/images/qq.jpeg" alt="QQ 群二维码" height="200" /><br>QQ 群</td>
</tr>
</table>
</details>

<br>

<div align="center">

<a href="https://star-history.com/#jimuzhe/tiez-clipboard&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=jimuzhe/tiez-clipboard&type=Date&theme=dark" />
    <img src="https://api.star-history.com/svg?repos=jimuzhe/tiez-clipboard&type=Date" alt="Star 趋势" width="640" />
  </picture>
</a>

[GPL-3.0](LICENSE) © TieZ

</div>
