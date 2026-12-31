<div align="center">

<img src="design/icons/dayward-app.png" width="80" alt="循日 · 翻页">

# 循日 Dayward

**打开看板管理会员，回到桌面看还剩几天。**

Windows 11 x64 · 本地存储 · 无需登录

[下载 Windows 候选版](https://github.com/AsagiriYuan/Dayward/releases/tag/v0.2.0-rc.1)　·　[使用手册](docs/guide.md)　·　[更新记录](CHANGELOG.md)　·　[反馈问题](https://github.com/AsagiriYuan/Dayward/issues)

[![Windows](https://github.com/AsagiriYuan/Dayward/actions/workflows/windows-preview.yml/badge.svg?branch=main)](https://github.com/AsagiriYuan/Dayward/actions/workflows/windows-preview.yml)
[![GPL-3.0-only](https://img.shields.io/badge/license-GPL--3.0--only-21644e)](LICENSE)

<img src="docs/screenshots/studio/studio-light.png" width="960" alt="我的订阅列表和夸克网盘的到期日、剩余进度与实付金额">

</div>

**当前可下载版本为 Studio · v0.2.0-rc.1**，适用于 Windows 11 x64。[下载 ZIP](https://github.com/AsagiriYuan/Dayward/releases/download/v0.2.0-rc.1/Dayward-v0.2.0-rc.1-windows-x64.zip) · [SHA-256 校验文件](https://github.com/AsagiriYuan/Dayward/releases/download/v0.2.0-rc.1/Dayward-v0.2.0-rc.1-windows-x64.zip.sha256) · [历史版本](https://github.com/AsagiriYuan/Dayward/releases)

升级前请先[导出备份](#数据与升级)，并从托盘退出旧版。完整解压后再运行，新旧版本共用同一份本机存档。

## 记下一个日期就能开始

1. 完整解压 Windows x64 便携包，双击 `dayward.exe`。
2. 在「我的订阅」点「添加订阅」，选平台或输入名称，用日期轮盘指定到期日。补填开通日期后，外圈会显示剩余进度。
3. 选中订阅查看详情，续费时点「记录续费」。想把倒计时放到桌面，在「桌面组件」选最多三项，打开「显示桌面卡」。

| 深色模式 | 到期月历 |
| :---: | :---: |
| ![深色订阅详情](docs/screenshots/studio/studio-dark.png) | ![展开侧栏日历](docs/screenshots/studio/calendar.png) |

## 日常使用

- **查到期日**　在列表上方搜索、筛选，或展开侧栏的「到期月历」查看某天的订阅。按日历月计算周期，1 月 31 日开通一个月会落在 2 月最后一天。到期后保留记录。
- **看实际花费**　添加或续费时选填实付金额，在「消费账本」查看累计实付和逐笔明细。[统计口径](docs/guide.md#订阅消费)
- **定制桌面卡**　支持拖动、边缘吸附和位置锁定。主窗口与卡片可分别使用纯色或 Windows Acrylic。
- **提前提醒**　可选提前 1、3、7 天，支持夜间免打扰。开启后关闭窗口会保留托盘进程，完全退出后暂停提醒。

| 消费账本 | 桌面组件 |
| :---: | :---: |
| ![按订阅查看实付](docs/screenshots/studio/ledger.png) | ![选择桌面卡](docs/screenshots/studio/widgets-light.png) |

<details>
<summary>小窗口里的日期选择与续费</summary>

| 滚动选择到期日 | 确认续费前核对金额 |
| :---: | :---: |
| ![日期轮盘](docs/screenshots/studio/wheel-small.png) | ![续费日期与实付金额](docs/screenshots/studio/renew-small.png) |

</details>

截图来自 Windows 原生程序，使用示例数据。[开发计划](docs/studio/README.md)

## 数据与升级

循日不连接会员平台，不读取账户或代扣费用。存档位于 `%LOCALAPPDATA%\Dayward\members.json`，上一份有效记录保存在 `members.bak`。备份为明文 JSON，可能包含会员名称、实付金额和自定义图标，请勿公开上传。支持读取格式 1、2 和 3。带有消费记录的存档会升级到格式 3，v0.1.0-preview.1 无法打开。

升级前在「设置 → 备份与恢复」导出备份，从托盘退出循日后再替换程序。「仅补充」按编号去重并预览累计金额变化。发生冲突时默认保留本机金额，旧备份请先核对同名会员。详见[备份与恢复](docs/guide.md#备份与恢复)。

## 试用范围

面向 Windows 11 x64。桌面卡依赖 Explorer，挂载失败时仍可使用看板。Acrylic 在不支持的系统上可能回退。无边框测试窗口已通过本机测试。实际游戏帧时间、混合缩放多屏和 Explorer 重启仍需验证。[查看验收记录](docs/studio/acceptance.md)

<details>
<summary>校验下载文件</summary>

将 ZIP 与同名的 `.sha256` 文件放在同一目录，在 PowerShell 中运行以下命令。返回 `True` 表示哈希一致。

```powershell
$file = 'Dayward-v0.2.0-rc.1-windows-x64.zip'
(Get-FileHash $file -Algorithm SHA256).Hash -eq (Get-Content "$file.sha256").Split(' ')[0]
```

</details>

## 从源码构建

使用 Windows x64、Rust stable MSVC、Visual Studio C++ 桌面开发工具、Windows SDK 和 PowerShell 7。项目使用 Rust、Slint 软件渲染和 Win32。

```powershell
# 在此版本的源码根目录执行
cargo test --locked --release
cargo build --locked --release
./scripts/New-PreviewPackage.ps1
./scripts/Test-Package.ps1
```

程序位于 `target/release/dayward.exe`，发布包位于 `target/packages`。参见[构建与发布](docs/releasing.md)和[Studio 架构与迁移](docs/studio/architecture.md)。

## 许可证

Copyright © 2026 AsagiriYuan 和循日贡献者。项目以 [GNU GPL 版本 3](LICENSE)（`GPL-3.0-only`）发布，不提供担保。

第三方依赖与图标沿用各自的许可证。参见 [Slint](https://github.com/slint-ui/slint)、[会员图标来源与声明](design/icons/members/README.md)及 [Kubai Icons 许可](design/icons/LICENSE-KUBAI.txt)。平台商标归各自权利人所有。
