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
./scripts/New-ReleaseNotes.ps1
```

打包前重新编译。校验脚本会核对 Windows 文件版本、产品版本和预发布标记，避免将旧程序打进新版压缩包。打包脚本按 Cargo.toml 中的版本命名文件，读取 Cargo.lock 和 Windows 依赖树。许可声明来自 Cargo 本地依赖源码，缺失许可会中止打包。Taffy 0.15.1 的 MIT 文本取自[对应源码提交](https://github.com/DioxusLabs/taffy/blob/0064bd54cbe38bf1d8bcd6ec6ab0704d45fb048a/LICENSE)。更新依赖时复核声明及脚本中的共享许可映射。

在可交互桌面上另跑原生场景。测试使用独立存档，会短暂显示窗口和桌面组件。下列环境变量仅在测试进程使用。

```powershell
$env:DAYWARD_RUN_GUI_TEST = '1'
$env:DAYWARD_RUN_STYLE_INPUT_TEST = '1'
$env:DAYWARD_FORM_PREVIEW_DIR = Join-Path $PWD 'target/screenshots'
cargo test --locked --release -- --include-ignored --test-threads=1
```

常规原生流程末尾会模拟混合 DPI 双屏。为查看位置和尺寸，在上方命令的最后追加 `--nocapture`，检查 9 条 `Simulated display scale` 输出。拖到 150% 副屏后锁定，断开副屏，按 125%、175%、200% 恢复和调整，再断开并以 100%、150% 接回。最后一次应回到初次拖动的坐标和尺寸。每步校验窗口、快照、无边框、透明边缘、锁定状态和原始存档。运行 `./scripts/Test-Display.ps1` 可另测主窗口五档缩放。两项测试都不改变系统显示设置。

### 从 ZIP 验证首次启动和升级

在可交互桌面退出已有循日实例，执行 `./scripts/Test-Package.ps1 -SmokeTest`。脚本校验 ZIP 后解压到含空格的中文目录，调用 `Test-Startup.ps1`。共 12 个场景。正常启动覆盖空目录、Preview 1、格式 2、格式 3、有效主档附带损坏备份。可恢复场景包括主档损坏、主档缺失、会员编号重复。阻止启动的场景包括新版本主档附带旧备份、主档和备份同时损坏、主档损坏且无备份、仅剩损坏备份。格式 3 样本在临时副本中关闭提醒，避免关闭窗口后驻留托盘。脚本核对主窗口、响应、正常退出和文件哈希。异常样本先以静默模式启动并验证退出。手动启动时，可恢复样本分别测试取消、恢复和重开，其余样本验证启动错误对话框。静默退出、取消、报错及正常重开后比对存档目录中的文件名和哈希。实际写入升级与金额由 `cargo test --locked --release upgrade_preview_profiles` 验证。

已有实例仍在使用时，可先运行 `./scripts/New-BenchmarkBuild.ps1`，成功后运行 `./scripts/Test-Startup.ps1`。此模式使用隔离的单实例标识、托盘和登录启动注册表路径。每次修改应用后重新构建隔离版。结果单独记录，正式包启动和全新 Windows 验收仍需另测。

### 原生专项

在空闲的交互桌面上单独运行。每次新开 PowerShell 7 会话，先设置 `$env:DAYWARD_RUN_GUI_TEST = '1'`，再按表格设置对应的环境变量为 `'1'`，最后运行下方命令。各场景共享同一段启动流程，分开执行以免前一个分支提前返回。

| 场景 | 额外环境变量 | 验收方法 |
| --- | --- | --- |
| 跨日与唤醒 | `DAYWARD_ROLLOVER_TEST` | 模拟闰日午夜、免打扰结束、存档冲突及跨月唤醒。使用临时存档和内存通知记录，不改系统时间，不投递通知 |
| 首次使用 | `DAYWARD_RUN_FIRST_PAGE` | 独立空存档下点击恢复与添加入口，切换周期单位，保存并清除日期筛选。可将 `DAYWARD_FORM_PREVIEW_DIR` 指向已存在的目录保存截图 |
| 外部窗口遮挡 | `DAYWARD_RUN_PASSIVE_TEST` | 静默启动，将测试卡放在已有前台应用窗口下方。两种材质各检查 18 次，要求卡片中心和四角一直由同一窗口覆盖，循日保持后台 |
| 无边框全屏 | `DAYWARD_RUN_OCCLUSION_TEST` | 两种卡片材质各采样 18 次，核对前台窗口、卡片位置命中和置顶状态。期间模拟任务栏重建 |
| 显示桌面 | `DAYWARD_RUN_ACRYLIC_TEST`、`DAYWARD_RUN_DECK_ACRYLIC_TEST`、`DAYWARD_RUN_SHOW_DESKTOP_TEST` | 临时切换显示桌面并还原，检查卡片命中与主窗口、卡片材质 |

```powershell
cargo test --locked --release native_tests::native_flow -- --ignored --test-threads=1 --nocapture
```

也可在 PowerShell 7.4 或更高版本中使用下列脚本。每一轮启动独立的测试进程，日志保存在 `target/occlusion`。默认仅运行静默遮挡测试，显式选择 Borderless 才会切换前台窗口。请在空闲桌面依次运行。

```powershell
./scripts/Test-Occlusion.ps1 -Mode Passive -Repeat 3
./scripts/Test-Occlusion.ps1 -Mode Borderless -Repeat 3
```

每种材质取样 18 次，间隔约 50 毫秒。每次核对卡片可见、非置顶、禁止激活，以及中心和四角的窗口命中结果。每种材质分别模拟任务栏重建和系统唤醒。另用 Windows 前台切换事件检查采样间隙，仅监听测试进程。静默模式从启动前开始监听。无边框模式在确认测试窗已获得前台后开始监听。若前台基线不成立，该轮不能作为通过依据。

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

### 500 条订阅交互专项

在独立的 PowerShell 7 进程中运行。测试使用隔离存档，原生窗口需要保持可见，运行期间避免调整窗口大小。不要同时设置其他专项变量。

```powershell
$env:DAYWARD_RUN_GUI_TEST = '1'
$env:DAYWARD_INTERACTION_TEST = '1'
$env:DAYWARD_FORM_PREVIEW_DIR = (New-Item -ItemType Directory -Force target/interaction).FullName
cargo test --release --locked native_tests::native_flow -- --ignored --test-threads=1 --nocapture
```

每轮在 1120 × 760 逻辑像素下，交替点击「桌面组件」与「我的订阅」12 次，随后做 20 次快速反向切换，向下滚动 100 次。测试检查目标页面、末项可点击、方向键跨屏和筛选结果。记录 `paint_us` 后的阶段名及各次 WM_PAINT 处理完成时距本阶段输入开始的微秒数。各段首值用于比较首次重绘，其余相邻差值用于比较同段重绘间隔，不跨段求差。滚动段的重绘序列相对于首个滚动输入计算。另读 `wheel_us` 获取每次滚动事件派发至下次重绘完成的微秒数。若下一次输入到达前未见重绘则记为 null，触及边界时尤其需要区分无位移与卡顿。对比前后使用同一缩放、同一优化等级，各至少三轮。软件重绘间隔不能用来推算显示器实际呈现帧率。

### 原生动效绘制间隔

在空闲的 Windows 交互桌面使用独立 PowerShell 7 进程。使用 780 × 570 逻辑像素的临时窗口，不调整大小。与其他专项分开执行。

```powershell
$env:DAYWARD_RUN_GUI_TEST = '1'
$env:DAYWARD_CADENCE_TEST = '1'
New-Item -ItemType Directory -Force target | Out-Null
foreach ($n in 1..5) {
    cargo test --release --locked native_tests::native_flow -- --ignored --test-threads=1 --nocapture *>"target/cad$n.log"
    if ($LASTEXITCODE) { throw "Motion test failed on run $n" }
}
```

每段以 `cadence_us` 输出从操作到各次 WM_PAINT 处理完成的微秒数。相邻时间戳相减得到绘制间隔。测量期间不逐帧截图。注意区分动效结束后的空闲和动画中途停顿，Windows 绘制消息不等同于实际呈现帧。专项校验快速切换后的订阅、日期、弹层状态和减少动态效果时的直接切换。

### 启动至首次点击反馈

在空闲的 Windows 交互桌面用独立 PowerShell 7 进程运行。脚本会依次启动隔离测试窗口，要求主窗口使用展开的宽侧栏布局，客户区至少 1050 × 650 逻辑像素。保持窗口可见，勿移动、遮挡或点击它。每次调整程序后重新构建隔离版。

```powershell
./scripts/New-BenchmarkBuild.ps1
./scripts/Measure-Startup.ps1 -Runs 10 -OutputPath target/startup-final.csv
```

每轮分别使用全新临时目录、3 条模拟订阅、500 条模拟订阅。脚本只向本次启动的进程发送鼠标移动和左键消息。通过 GDI 在内存中采样窗口左上区域，输出计时和计数，不保存屏幕图像。若更改侧栏位置、配色或标题，须复核识别范围。运行前后的文件缓存没有清空。

- 同一起点为调用 Process.Start 前。ProcessMs 为调用返回，WindowMs 为识别主窗口，ContentMs 为识别到品牌、首页选中项和内容区标题对比，ResponseMs 为首次识别桌面组件选中态和标题。ClickMs 单独从发出点击前计到首次反馈。
- InitialWhiteSamples 和 LaterWhiteSamples 是首次内容前后区域网格采样点全部接近白色的次数。遮挡和采样间隔会影响结果。首个内容样本之后继续测到点击反馈后 300 ms。
- SelectionSteps 按选中底色中心向下移动超过 1 逻辑像素计数。MaxStepGapMs 和 LastStepMs 描述可测移动间隔与最后一次可测移动，MaxSampleGapMs 描述采样间隔。缓动尾段可能合并多个微小移动。这些数据不能换算成实际显示帧率。

### 反复切页与托盘恢复

在单独的 PowerShell 7 进程中执行。测试会显示窗口并通过托盘唤回主窗，请使用空闲的交互桌面。仅使用测试存档、测试注册表路径及独立托盘标识。轮数可设为 1 到 1000，勿与其他专项变量混用。

```powershell
$env:DAYWARD_RUN_GUI_TEST = '1'
$env:DAYWARD_LIFECYCLE_TEST = '100'
New-Item -ItemType Directory -Force target | Out-Null
cargo test --release --locked native_tests::native_flow -- --ignored --test-threads=1 --nocapture *>target/lifecycle.log
if ($LASTEXITCODE) { Get-Content target/lifecycle.log -Tail 20; throw 'Lifecycle test failed' }
Get-Content target/lifecycle.log | Where-Object { $_ -match '^life,' } | Set-Content target/lifecycle.csv
```

每轮通过 Slint 切换设置、账本和编辑器，回到首页采样。每十轮和最后一轮额外显示三卡，发送关闭请求，经托盘打开窗口，再隐藏三卡。最后一轮另等三秒复采。记录启动后的毫秒数、专用字节、进程句柄、GDI 和 USER 对象数。可见性异常、提前退出或存档字节变化会导致失败。资源趋势需单独检查，建议对照首个完整十轮与后续相同状态，排除首次加载。此测试不测空闲 CPU、长期静默唤醒或游戏帧时间。

### 空闲资源测量

使用 PowerShell 7。默认脚本测量正式 Release，要求先退出所有循日实例。日常实例需要继续运行时，可在源代码副本中构建隔离版。它使用独立的进程互斥量、托盘接收窗口和登录配置路径，启动时检查临时数据目录。两种方式都使用三条模拟订阅。隔离版不应作为发行包。

```powershell
./scripts/New-BenchmarkBuild.ps1
$bench = @{ Isolated = $true }
./scripts/Measure-Desktop.ps1 @bench -BoardOnly -OutputPath target/board.json
./scripts/Measure-Desktop.ps1 @bench -BoardOnly -Acrylic -OutputPath target/board-acrylic.json
./scripts/Measure-Desktop.ps1 @bench -OutputPath target/cards.json
./scripts/Measure-Desktop.ps1 @bench -Acrylic -OutputPath target/cards-acrylic.json
./scripts/Measure-Desktop.ps1 @bench -QuietLogin -OutputPath target/quiet-cards.json
./scripts/Measure-Desktop.ps1 @bench -QuietLogin -Acrylic -OutputPath target/quiet-acrylic.json
./scripts/Measure-Desktop.ps1 @bench -TrayOnly -OutputPath target/tray.json
```

正式构建复验时跳过第一行并将 `$bench` 设为 `@{}`。每次预热 60 秒，采样 300 秒，约每 5 秒记录一次。不要在测量期间操作测试窗口。比较数据时保留 JSON 里的构建哈希、设备信息和原始样本。峰值是采样点的最大值，内存使用十进制 MB，CPU 按逻辑处理器总数归一化。CPU 时间无增量时报告为未检出。首次发现窗口、图标的延迟仅供定位启动问题，不能等同于首次可交互时间。

- 默认先打开主窗，确认三卡挂载后关闭主窗。`-QuietLogin` 直接从静默登录路径启动三卡，`-TrayOnly` 仅显示托盘图标。两者都不登记登录启动项。启动时约每 50 毫秒检查一次前台及顶层窗口，共 60 次。预热后随采样复查，不能排除采样间隙的短暂切换。
- `-BoardOnly` 单测主窗。`-Acrylic` 校验对应窗口的系统材质，发生回退即终止。托盘使用 Shell 图标查询，桌面卡使用窗口归属和挂载状态检查。正式版的默认脚本禁止与其他循日实例混跑。

## 预览发布说明

`scripts/New-ReleaseNotes.ps1` 从 CHANGELOG.md 第一条二级标题读取当前版本，标题使用 `## v0.2.0-rc.1 · Studio 候选版` 这样的格式。其下的小节用三级标题。脚本核对 Cargo 版本与 ZIP 校验值，生成 `target/packages/notes.md`。本地预览中的链接指向将要创建的标签，发布前可先检查仓库内对应文件。其他仓库可传 `-Repository 所有者/仓库名`。

发布任务使用同一次构建生成的说明。下载构建产物后会重新计算压缩包的 SHA-256，并核对说明里的值。不同时间打出的 ZIP 可能有不同哈希，勿把本机的哈希写死在发布文案中。

## 发布步骤

1. 更新 Cargo.toml、Cargo.lock、CHANGELOG.md。发布成功并验证附件后，再更新 README 下载链接与校验示例。复核截图中只有示例数据。
2. 推送 main 或提交合并请求。[Windows 工作流](../.github/workflows/windows-preview.yml)运行格式、Clippy、非交互测试和构建。Windows 构建机再从 ZIP 解压运行程序，执行 12 种启动场景。全部通过后才上传构建产物。手动运行仅构建。
3. 在要发布的提交创建带注释的标签，格式为小写 v 加 Cargo.toml 中的完整版本。使用下面的命令推送新标签。

```powershell
$version = (cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json).packages[0].version
git tag -a "v$version" -m "Dayward v$version"
git push origin "refs/tags/v$version"
```

只有标签推送才会触发发布任务，版本不匹配会中止。发布任务复用同次 Windows 构建的 ZIP 和 SHA-256 文件，校验通过后创建 GitHub Release。版本带连字符时标记为预发布。GitHub 提供标签对应的源码归档。已发布的标签保留不动，修复后递增版本。
