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

打包脚本按 Cargo.toml 中的版本命名文件，读取 Cargo.lock 和 Windows 依赖树。许可声明来自 Cargo 本地依赖源码，缺失许可会中止打包。Taffy 0.15.1 的 MIT 文本取自[对应源码提交](https://github.com/DioxusLabs/taffy/blob/0064bd54cbe38bf1d8bcd6ec6ab0704d45fb048a/LICENSE)。更新依赖时复核声明及脚本中的共享许可映射。

在可交互桌面上另跑原生场景。测试使用独立存档，会短暂显示窗口和桌面组件。下列环境变量仅在测试进程使用。

```powershell
$env:DAYWARD_RUN_GUI_TEST = '1'
$env:DAYWARD_RUN_STYLE_INPUT_TEST = '1'
$env:DAYWARD_FORM_PREVIEW_DIR = Join-Path $PWD 'target/screenshots'
cargo test --locked --release -- --include-ignored --test-threads=1
```

## 桌面实测

测试使用临时存档，运行前退出其他循日实例。脚本分别检查主窗口和桌面卡是否可见。纯色和 Acrylic 三卡模式使用 60 秒预热和 300 秒采样，主窗口作一分钟对照。Acrylic 测试要求检测到独立的非激活弹窗，回退到纯色时停止。CPU 按逻辑处理器总数归一化，内存采用十进制 MB。

```powershell
./scripts/Measure-Desktop.ps1 -OutputPath target/desktop.json
./scripts/Measure-Desktop.ps1 -Acrylic -OutputPath target/glass.json
./scripts/Measure-Desktop.ps1 -BoardOnly -WarmupSeconds 10 -SampleSeconds 60 -OutputPath target/board.json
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
