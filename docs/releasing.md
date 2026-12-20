# 构建与发布

## 本地复核

在 Windows 11 x64 的仓库根目录使用 PowerShell 7。安装 Rust stable MSVC、rustfmt、Clippy、MSVC 桌面开发工具和 Windows SDK。

```powershell
cargo fmt --check
cargo clippy --locked --release --all-targets -- -D warnings
cargo test --locked --release
cargo build --locked --release
./scripts/New-PreviewPackage.ps1
./scripts/Test-Package.ps1
```

打包前重新编译。校验脚本会核对 Windows 文件版本、产品版本和预发布标记，避免将旧程序打进新版压缩包。打包脚本按 Cargo.toml 中的版本命名文件，读取 Cargo.lock 和 Windows 依赖树。许可声明来自 Cargo 本地依赖源码，缺失许可会中止打包。Taffy 0.15.1 的 MIT 文本取自[对应源码提交](https://github.com/DioxusLabs/taffy/blob/0064bd54cbe38bf1d8bcd6ec6ab0704d45fb048a/LICENSE)。更新依赖时复核声明及脚本中的共享许可映射。

在可交互桌面上另跑原生场景。测试使用独立存档，会短暂显示窗口和桌面组件。下列环境变量仅在测试进程使用。

```powershell
$env:DAYWARD_RUN_GUI_TEST = '1'
$env:DAYWARD_RUN_STYLE_INPUT_TEST = '1'
$env:DAYWARD_FORM_PREVIEW_DIR = Join-Path $PWD 'target/screenshots'
cargo test --locked --release -- --include-ignored --test-threads=1
```

### 从 ZIP 验证首次启动和升级

在可交互桌面退出已有循日实例，执行 `./scripts/Test-Package.ps1 -SmokeTest`。脚本先核验 ZIP，再将其解压到带空格和中文的临时路径，分别用空目录、模拟 Preview 1 和格式 2 的存档启动，核对窗口响应、正常退出和旧存档哈希。启动检查不自动保存修改。格式升级、金额与备份内容由 `cargo test --locked --release upgrade_preview_profiles` 验证。此步骤复用本机系统环境，不能替代干净虚拟机安装。

### 原生专项

在空闲的交互桌面上单独运行。每次新开 PowerShell 7 会话，先设置 `$env:DAYWARD_RUN_GUI_TEST = '1'`，再按表格设置对应的环境变量为 `'1'`，最后运行下方命令。各场景共享同一段启动流程，分开执行以免前一个分支提前返回。

| 场景 | 额外环境变量 | 验收方法 |
| --- | --- | --- |
| 首次使用 | `DAYWARD_RUN_FIRST_PAGE` | 独立空存档下点击恢复与添加入口，切换周期单位，保存并清除日期筛选。可将 `DAYWARD_FORM_PREVIEW_DIR` 指向已存在的目录保存截图 |
| 外部窗口遮挡 | `DAYWARD_RUN_PASSIVE_TEST` | 静默启动，将测试卡放在已有前台应用窗口下方。三种材质各检查 18 次，要求卡片中心和四角一直由同一窗口覆盖，循日保持后台 |
| 实时磨砂暂停与恢复 | `DAYWARD_RUN_PASSIVE_TEST`、`DAYWARD_RUN_WALLPAPER_ENGINE_TEST` | 在普通前台窗口下运行，要求 Wallpaper Engine 有真实画面。模拟该窗口覆盖整块屏幕，检查停止取帧、释放图像、恢复取帧和手动停用 |
| 壁纸反复暂停 | `DAYWARD_RUN_PASSIVE_TEST`、`DAYWARD_RUN_WALLPAPER_ENGINE_TEST`、`DAYWARD_RUN_WALLPAPER_STRESS_TEST` | 在外部窗口遮挡测试后反复模拟全屏边界 20 次。每轮等待画面清空、采集线程退出、空闲检测周期生效，再恢复正常检测并等待真实画面。最后关闭实时壁纸并检查采集线程退出 |
| 无边框全屏 | `DAYWARD_RUN_OCCLUSION_TEST` | 三种卡片材质各采样 18 次，核对前台窗口、卡片位置命中和置顶状态。期间模拟任务栏重建 |
| 实时壁纸 | `DAYWARD_RUN_WALLPAPER_ENGINE_TEST`、`DAYWARD_RUN_WALLPAPER_DRAG_TEST` | 需 Wallpaper Engine 正在渲染有变化的壁纸。检查移动和缩放时的取景范围及窗口右侧 7 个像素 |
| 显示桌面 | `DAYWARD_RUN_ACRYLIC_TEST`、`DAYWARD_RUN_DECK_ACRYLIC_TEST`、`DAYWARD_RUN_SHOW_DESKTOP_TEST` | 临时切换显示桌面并还原，检查卡片命中与主窗口、卡片材质 |

```powershell
cargo test --locked --release native_tests::native_flow -- --ignored --test-threads=1 --nocapture
```

外部窗口测试期间保持一个足够覆盖测试卡的普通应用在前台，切换窗口、窗口移出卡片或被其他浮层遮挡都会使结果无效。仅检查窗口句柄、覆盖范围、卡片材质与后台状态，不采集前台应用内容。

单独复核托盘时，在设置 `DAYWARD_RUN_GUI_TEST` 的会话中执行 `cargo test --locked --release tray::tests::native_icon_lifecycle -- --ignored --test-threads=1 --nocapture`。测试只操作临时创建的图标。

## 桌面实测

脚本的 `FirstWindowMs` 从调用 Start-Process 前计时。普通启动约每 10 毫秒检测看板，静默登录约每 50 毫秒检测桌面卡。该值包含进程创建与轮询延迟，不代表首帧绘制完成或可交互时间。`CPUTimeMs` 为采样期间进程累计 CPU 时间的增量，零值可能来自计时精度。

`Samples` 按约 5 秒间隔保存相对时间、专用字节、进程句柄数、GDI 对象数、USER 对象数和累计 CPU 时间。平均专用内存按每个样本到下一样本的时长加权。最后一个采样点也核对窗口状态。启动和采样期间如果未检测到指定材质，脚本会报错。查看首尾与波动范围时，可在运行下方桌面实测命令后使用以下命令。

```powershell
$run = Get-Content -Raw target/desktop.json | ConvertFrom-Json
$run.Samples | Select-Object -First 1 -Last 1
$run.Samples | Measure-Object -Property PrivateBytes,Handles,GdiObjects,UserObjects -Minimum -Maximum
```

复测像素转换时，使用以下命令对每组代表性尺寸分别执行 150 次新旧算法。输出为单次平均耗时，测试覆盖七种尺寸的结果一致性，性能数值不作为 CI 通过条件。

```powershell
$env:DAYWARD_BENCH_PIXELS = '1'
try {
    cargo test --locked --release rounded_pixels_match_reference -- --nocapture
} finally {
    Remove-Item Env:DAYWARD_BENCH_PIXELS
}
```

测试使用临时存档，运行前退出其他循日实例。脚本分别检查主窗口和桌面卡是否可见。纯色和 Acrylic 三卡模式使用 60 秒预热和 300 秒采样，主窗口作一分钟对照。Acrylic 测试要求检测到独立的非激活弹窗，回退到纯色时停止。CPU 按逻辑处理器总数归一化，内存采用十进制 MB。

```powershell
./scripts/Measure-Desktop.ps1 -OutputPath target/desktop.json
./scripts/Measure-Desktop.ps1 -Acrylic -OutputPath target/glass.json
./scripts/Measure-Desktop.ps1 -BoardOnly -WarmupSeconds 10 -SampleSeconds 60 -OutputPath target/board.json
```

使用 `-QuietLogin` 可通过 `--login --quiet` 直接启动三张卡，不打开看板，也不登记启动项。启动时每隔约 50 毫秒检查一次，共 60 次。若循日取得前台焦点，或出现可激活、置顶的可见顶层窗口，脚本报告失败。预热后随内存采样复查。该检查不能排除采样间隙发生的短暂切换。

```powershell
./scripts/Measure-Desktop.ps1 -QuietLogin -WarmupSeconds 10 -SampleSeconds 60
./scripts/Measure-Desktop.ps1 -QuietLogin -Acrylic -WarmupSeconds 10 -SampleSeconds 60
```

## 发布步骤

1. 更新 Cargo.toml、Cargo.lock、CHANGELOG.md、README 下载链接与校验示例。复核截图中只有示例数据。
2. 推送 main 或提交合并请求。[Windows 工作流](../.github/workflows/windows-preview.yml)运行格式、Clippy、非交互测试、构建和 ZIP 校验，上传可下载的构建产物。手动运行仅构建。
3. 在要发布的提交创建带注释的标签，格式为小写 v 加 Cargo.toml 中的完整版本。使用下面的命令推送新标签。

```powershell
$version = (cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json).packages[0].version
git tag -a "v$version" -m "Dayward v$version"
git push origin "refs/tags/v$version"
```

只有标签推送才会触发发布任务，版本不匹配会中止。发布任务复用同次 Windows 构建的 ZIP 和 SHA-256 文件，校验通过后创建 GitHub Release。版本带连字符时标记为预发布。GitHub 提供标签对应的源码归档。已发布的标签保留不动，修复后递增版本。
