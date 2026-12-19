<div align="center">

<img src="design/icons/dayward-app.png" width="80" alt="循日纸日历">

# 循日 Dayward

**打开看板管理会员，回到桌面看还剩几天。**

Windows 11 x64 · 本地存储 · 无需登录

[下载 Windows 预发布版](https://github.com/AsagiriYuan/Dayward/releases/tag/v0.1.0-preview.1)　·　[使用手册](docs/guide.md)　·　[更新记录](CHANGELOG.md)　·　[反馈问题](https://github.com/AsagiriYuan/Dayward/issues)

[![Windows](https://github.com/AsagiriYuan/Dayward/actions/workflows/windows-preview.yml/badge.svg?branch=main)](https://github.com/AsagiriYuan/Dayward/actions/workflows/windows-preview.yml)
[![GPL-3.0-only](https://img.shields.io/badge/license-GPL--3.0--only-21644e)](LICENSE)

<img src="docs/screenshots/board.png" width="780" alt="循日会员看板，夸克网盘还剩 9 天，其余会员按到期日排列">

</div>

**版本说明**　预览版 11 优化桌面卡重绘，详见[性能实测](docs/windows-validation.md)。[首次记账引导](docs/screenshots/empty-ledger.png) · [深色设置](docs/screenshots/settings-dark.png)。桌面卡支持[浅色](docs/screenshots/deck-light.png)、[深色](docs/screenshots/deck-dark.png)和[紧凑布局](docs/screenshots/deck-compact.png)。[查看空手帐](docs/screenshots/first-page.png) · [查看按周期添加](docs/screenshots/first-period.png)。公开下载为[预览版 1](https://github.com/AsagiriYuan/Dayward/tree/v0.1.0-preview.1)，尚未包含订阅手帐和消费账本。

要试用仓库里的开发版，可在 [Windows 构建记录](https://github.com/AsagiriYuan/Dayward/actions/workflows/windows-preview.yml?query=branch%3Amain) 中选择成功的 `main` 构建，登录 GitHub 后下载 `Dayward-windows-x64`，或[从源码构建](#从源码构建)。升级前请先[导出备份](#数据与升级)。

## 记下一个日期就能开始

1. 在 [Releases](https://github.com/AsagiriYuan/Dayward/releases) 下载文件名以 `windows-x64.zip` 结尾的压缩包，完整解压到固定目录，双击 `dayward.exe`。
2. 点「添加会员」，选平台或直接输入名称。只填到期日即可看倒计时，补上开通日还能看周期剩余比例。
3. 需要常看时，到「桌面组件」勾选最多三项，再点「显示桌面卡」。关闭主窗口后，轻点桌面卡可回到看板。

| 紧凑深色看板 | 平台与会员资料 |
| :---: | :---: |
| ![深色看板展示临期项目和剩余进度](docs/screenshots/compact-dark.png) | ![选择平台后自动填入图标和名称](docs/screenshots/add-member.png) |

## 日常使用

- **订阅手帐**　点侧栏月历中带圆点的日期查看当天到期的会员。再次点击取消筛选，点击月份标题回到本月。
- **消费账本**　在添加或续费时选填人民币实付金额。看板底部显示累计花费，点「查看账本」查看每项会员的金额、笔数和占比，选中会员可查看逐笔记录。[账本截图](docs/screenshots/ledger.png) · [统计口径](docs/guide.md#订阅消费)
- **日期按日历算**　1 月 31 日开通一个月会落在 2 月最后一天。平台显示的日期有差异时，可以直接指定。到期后保留记录，手动续费只更新本机日期。
- **桌面卡按需开启**　支持拖动、边缘吸附和位置锁定。主窗口与卡片能分别选择纯色、Windows Acrylic 或壁纸磨砂。
- **提前提醒**　可选提前 1、3、7 天，支持夜间免打扰。开启后关闭窗口会保留托盘进程，完全退出后暂停提醒。
- **自己的图标库**　内置 18 个平台预设，可导入本地图片并保存自定义平台。浅色、深色、跟随系统和跟随时间可随时切换。

| 调整桌面卡 | 设置提醒 |
| :---: | :---: |
| ![桌面卡的尺寸、透明度和布局预览](docs/screenshots/desktop.png) | ![设置提前天数和免打扰时段](docs/screenshots/reminders.png) |

以上截图均来自 Windows 原生程序，使用示例数据。[查看通用设置](docs/screenshots/settings.png) · [查看开发进度](docs/development-status.md)

## 数据与升级

循日不连接会员平台，不读取账户或代扣费用。存档位于 `%LOCALAPPDATA%\Dayward\members.json`，上一份有效记录保存在 `members.bak`。备份为明文 JSON，可能包含会员名称、实付金额和自定义图标，请勿公开上传。可读取格式 1 和 2。带有消费记录的存档会升级到格式 3，旧程序无法打开。

升级前在「设置 → 备份与恢复」导出备份，从托盘退出循日后再替换程序。「仅补充」按编号去重并预览累计金额变化。发生冲突时默认保留本机金额，旧备份请先核对同名会员。详见[备份与恢复](docs/guide.md#备份与恢复)。

## 试用范围

面向 Windows 11 x64。桌面卡依赖 Explorer，挂载失败时仍可使用看板。Acrylic 在不支持的系统上可能回退。全屏游戏、混合缩放多屏和动态壁纸恢复仍需更多实机验证。[查看验收记录](docs/windows-validation.md)

<details>
<summary>校验下载文件</summary>

将 ZIP 与同名的 `.sha256` 文件放在同一目录，在 PowerShell 中运行以下命令。返回 `True` 表示哈希一致。

```powershell
$file = 'Dayward-v0.1.0-preview.1-windows-x64.zip'
(Get-FileHash $file -Algorithm SHA256).Hash -eq (Get-Content "$file.sha256").Split(' ')[0]
```

</details>

## 从源码构建

使用 Windows x64、Rust stable MSVC、Visual Studio C++ 桌面开发工具、Windows SDK 和 PowerShell 7。项目使用 Rust、Slint 软件渲染和 Win32。

```powershell
git clone https://github.com/AsagiriYuan/Dayward.git
Set-Location Dayward
cargo test --locked --release
cargo build --locked --release
./scripts/New-PreviewPackage.ps1
./scripts/Test-Package.ps1
```

程序位于 `target/release/dayward.exe`，发布包位于 `target/packages`。参见[构建与发布](docs/releasing.md)和[开发进度](docs/development-status.md)。

## 许可证

Copyright © 2026 AsagiriYuan 和循日贡献者。项目以 [GNU GPL 版本 3](LICENSE)（`GPL-3.0-only`）发布，不提供担保。

第三方依赖与图标沿用各自的许可证。参见 [Slint](https://github.com/slint-ui/slint)、[会员图标来源与声明](design/icons/members/README.md)及 [Kubai Icons 许可](design/icons/LICENSE-KUBAI.txt)。平台商标归各自权利人所有。
