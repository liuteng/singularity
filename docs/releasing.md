# 双平台免安装包与 GitHub Releases

[项目首页](../README.md) · [使用指南](README.md) · [构建流程](../.github/workflows/build.yml) · [发布流程](../.github/workflows/release.yml) · [Windows 验收](windows.md)

**下载应用**请打开 [GitHub Releases](https://github.com/liuteng/singularity/releases)，在同一版本的 **Assets** 中选择适合自己系统的 ZIP 和校验文件。若没有对应附件，可[从源码运行](../CONTRIBUTING.md#从源码运行)。`Source code` 归档只包含源码。

**制作发行包**请参考[本地构建](#本地构建)或[自动构建与人工发布](#自动构建与人工发布)。一次发布对应一个提交、一个版本和两个免安装包。版本号来自根目录 [Cargo.toml](../Cargo.toml) 的 `workspace.package.version`。以 0.1.0 为例，GitHub Release 的 **Assets** 应包含以下三个附件。

| 文件 | 内容 |
| --- | --- |
| `Singularity-v0.1.0-macOS-Universal.zip` | 支持 Apple Silicon 和 Intel 的 `Singularity.app`，最低 macOS 14 |
| `Singularity-v0.1.0-Windows-x64.zip` | Windows x64 MSVC 构建的 `Singularity.exe`、使用说明、许可证和可选验证脚本 |
| `SHA256SUMS.txt` | 两个 ZIP 的 SHA-256 校验值 |

免安装指解压即可运行。设置和设备身份保留在[本机数据目录或系统凭据存储](design.md#设备状态与数据目录)中。压缩包不包含 Codex CLI、账号、邀请码或运行时配置。在本机提供推理时，可登录 Codex 桌面版使用内置 CLI，或使用已登录的独立 CLI。

## 校验下载

将所选 ZIP 和同一 Release 的 `SHA256SUMS.txt` 保存到同一目录，在该目录执行相应命令。请按实际版本替换文件名。校验失败时停止运行该文件。

**macOS**

~~~sh
grep -F '  Singularity-v0.1.0-macOS-Universal.zip' SHA256SUMS.txt | shasum -a 256 -c -
~~~

**Windows PowerShell**

~~~powershell
$file = 'Singularity-v0.1.0-Windows-x64.zip'
$hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash.ToLowerInvariant()
if ((Get-Content SHA256SUMS.txt) -cnotcontains "$hash  $file") { throw 'Checksum mismatch' }
'OK'
~~~

macOS 包使用临时签名，未使用 Developer ID 签名及 Apple 公证。Windows 包未做 Authenticode 签名。系统可能提示来源未验证。校验值用于检查下载内容，仍需核对发布来源。校验通过后请阅读[首次启动与局域网默认设置](README.md#仅允许本机)。

## 自动构建与人工发布

> [!NOTE]
> 推送到 `main` 或提交 PR 只会测试和打包。正式发布需要在构建成功后单独推送版本标签。也可选择手动创建草稿，两种方式任选其一。

1. 更新工作区版本、`Cargo.lock`、[发布说明](../.github/release-notes.md)和版本示例。将改动合入 `main`，等待 **Test and package** 完成。
2. Linux 运行格式、站点与网关测试。macOS 执行 Clippy、回归测试和双架构构建。Windows 原生编译、测试并打包 x64 MSVC 程序。两个系统都从解压目录执行 `--version`。
3. 汇总任务必须等三个任务通过。它检查两个 ZIP 的名称、结构、文件类型、可执行权限和架构，生成并复核校验清单，上传 `release-files`。从 Actions 下载的外层归档还需解压一层。
4. 确认待发布提交和验收范围。Windows 真机窗口与推理未完成验收时，请保留开发预览说明。

### 通过标签正式发布

在已通过 `main` 推送构建的提交上执行以下命令。先核对提交号，确认该版本尚未创建标签或草稿。**推送标签会公开发布。**

~~~sh
git log -1 --oneline
tag="v$(python3 scripts/release.py version)"
git tag -a "$tag" -m "Singularity $tag" HEAD
git push origin "refs/tags/$tag"
~~~

**Publish release** 只接受与工作区版本一致的 `v主版本.次版本.修订号` 标签。它下载同一提交成功构建的 `release-files`，复核校验值和压缩包结构后发布。若构建尚未结束，等其成功后重新运行发布任务。完成后在 Releases 核对版本和三个附件。

### 手动创建草稿

在 **Actions → Test and package → Run workflow** 选择 `main`，勾选 `create_draft`。构建成功后会创建带三个附件的草稿。打开 **Releases**，复核提交、发布说明和附件后选择 **Publish release**。已有同版本发布时先核对，流程不会自动覆盖。

不要把交叉编译的 `-preview.zip`、单独的测试程序或打开过的用户数据目录当作正式发布附件。

## 本地构建

以下命令从仓库根目录执行。两个平台都需要 Rust stable 和 Python 3.9+。成品写入 `target/dist/`，同版本重建会替换对应 ZIP。

### macOS

安装完整 Xcode，确认开发者目录与本机一致。

~~~sh
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
rustup target add aarch64-apple-darwin x86_64-apple-darwin
./scripts/package-macos.sh
~~~

[macOS 打包脚本](../scripts/package-macos.sh) 分别编译两个架构并合并、签名、打包和解压验证。临时目录在脚本退出时清理，不会覆盖已有的开发版应用。[图形界面测试](design.md#开发验证) 需要可交互的桌面环境。

### Windows

在 Windows 11 x64 中安装 Visual Studio C++ Build Tools 和 Windows SDK，使用 PowerShell 运行。`python` 需指向 Python 3。交互式桌面上可加 `-TestWindow` 进行窗口和网关测试。

~~~powershell
rustup target add x86_64-pc-windows-msvc
.\scripts\package-windows.ps1
~~~

[Windows 脚本](../scripts/package-windows.ps1) 使用 MSVC 和静态 C 运行时，编译时通过 SDK 中的 `fxc.exe` 处理着色器。打包后会从解压出的可执行文件中检查应用图标，并运行 `--version`。[真机验收说明](windows.md) 包含可选的真实 Codex 调用。

### 合并校验

将两台构建机产出的同版 ZIP 放进同一个 `target/dist/`，不要混入别的 ZIP。运行以下命令只在本地生成校验文件。

~~~sh
python3 scripts/release.py pair
(cd target/dist && shasum -a 256 -c SHA256SUMS.txt)
~~~

要定位打包错误，可单独运行 `python3 -m unittest discover -s tests -p 'test_*.py'`。这些测试使用模拟文件头，可以在任一平台运行。
