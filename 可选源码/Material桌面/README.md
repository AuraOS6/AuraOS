# Material 桌面原型

本目录是可选的 Material 桌面原型源码（`可选源码/Material桌面/`），不影响默认构建与默认 ISO。

这是一个可选的 Rust 用户态桌面。默认构建仍使用主线的液态玻璃桌面。Material 运行时也接入主线的液态玻璃接口，仅显式请求该材质的节点使用这一效果。原型尝试把启动器、三段式底栏、文件管理和窗口操作组合到同一桌面中。最大化时底栏自动隐藏，指针到达屏幕最下面一行后再显示。

![Material 原型的启动器，1920×1080 后台启动实测](截图.png)

## 切换桌面风格

执行 `make material-iso` 生成双桌面镜像。默认从终端启动，`gui -1` 指定原版，`gui -2` 指定 Material。引导菜单也可直接选桌面，选择“上次使用的桌面”会读取上次应用的风格，没有记录时进入原版。原版的浅色、深色和液态玻璃仍可在“外观主题”中选择。

打开 **设置 → 个性 → 桌面风格**，选择 **Material 3**，再点 **应用并切换**。在 Material 3 中可按相同步骤切回 Liquid Glass。单击卡片只改变选择，按 Esc 取消。

- 切换会重新加载桌面并关闭桌面窗口，请先保存文件。内核无需重启。
- 两套桌面共用家目录的 `desktop-layout.bin`，保存图标大小、排列和拖动位置。
- 两套桌面分别保存外观和壁纸。Material 使用 `material-settings.json` 和 `material-wallpaper.cfg`，避免覆盖原版桌面的三种主题、音量、亮度与壁纸配置。
- 偏好写入家目录下的 `desktop-style.cfg`。系统以纯内存方式运行时，关机或重启会丢失选择。家目录支持持久化时，可通过“上次使用的桌面”恢复选择。
- 无法写入或核对配置时保持当前桌面。配置缺失、格式错误或 Material 包无法加载时，会话程序改用 Liquid Glass。
- 默认 `make` 镜像只包含原桌面，不显示双桌面切换入口。

## 构建双桌面镜像

在仓库根目录执行。先按仓库说明准备 Linux 构建环境和带 rust-src 的 nightly 工具链。额外需要 Python 3.10 或更新版本、Pillow 9.1 或更新版本、Pycairo、文泉驿微米黑和本机的 Material Symbols Rounded 字体。

```sh
sudo apt-get install python3-venv python3-dev libcairo2-dev pkg-config fontconfig fonts-wqy-microhei
python3 -m venv 编译产物/material-venv
. 编译产物/material-venv/bin/activate
python3 -m pip install "Pillow>=9.1" pycairo
# 将变量设为已安装或自行取得的字体文件路径。
export MATERIAL_SYMBOLS="$(fc-match -f '%{file}' 'Material Symbols Rounded')"
fc-query -f '%{family}\n' "$MATERIAL_SYMBOLS" | grep -F 'Material Symbols Rounded' || exit 1
make material-iso
```

可通过 MATERIAL_CJK 指定中文字体，通过 MATERIAL_LATIN 和 MATERIAL_MEDIUM 指定常规、中粗西文字体。默认使用系统的微米黑。变量均为字体文件路径。不要提交本地字体文件或构建输出。

输出为 `编译产物/AuraOS-Material.iso`。保留 `编译产物/AuraOS.iso` 和默认桌面包。两种镜像共用打包暂存目录，请分别构建。

- `gui -1` 直接加载 `run/Aura桌面2.0/Aura桌面2.0.aua`，`gui -2` 直接加载 `run/Material桌面/Material桌面.aua`。两条命令均以本次参数为准。只有引导菜单中的“上次使用的桌面”按保存的偏好选择启动包。
- 构建脚本会核对桌面程序内的类型标记。进入原版时，串口输出 `[desktop] aura-glass`，进入 Material 时输出 `[desktop] material-3`。如出现标记不匹配，请重新运行 `make material-iso`，检查虚拟机挂载的镜像路径和构建时间。
- 两套桌面在加载时绑定 `run/Aura图形引擎2.0/Aura图形引擎2.0.aua` 导出的 `aura_gfx_*` 函数。可用 `make engine` 单独构建这个共享服务。
- 原版壁纸沿用每包四张的归档，Material 的六张壁纸位于 `run/Material桌面/material01.pack`。双桌面构建将 38 张图标放进 `rootfs.pack`，仍按 `/run/aura_res/resNN.png` 访问。

## 实现与边界

- 准备脚本把主线 Cargo 工作区的源文件复制到编译产物中，再应用本目录的覆盖文件。在该目录生成字形、图标和六张壁纸的缩略图。公共图形引擎只增加一行像素的合成接口，窗口层增加最大化状态查询。
- 两套桌面和独立设置应用使用 `Aura设置2.0/src/显示.rs` 的显示页。分辨率取自驱动，`Aura运行时2.0/src/显示.rs` 负责读写家目录的 `display.cfg`、管理画布、转换输入坐标。图形入口和桌面分别从共享代码刷新画布与窗口布局。若修改这些逻辑，请改主线工作区，避免在覆盖目录再放一份。
- 桌面内的设置窗口即时切换分辨率和缩放。独立设置应用需要宿主提供窗口槽，保存的显示选项在下次启动桌面时读取。两套桌面还共用主题色和桌面风格选择。各自保留窗口外观、底栏和快捷操作。目前部分内置应用仍在桌面进程中。
- 两套桌面共用 `Aura运行时2.0/src/输入.rs` 和 `按键队列.rs`。重绘期间收到的短按按采样次序、位置和时间分发。原版单桌面包的堆预算调整为 96 MiB，给媒体解码和缩放画布留出空间。双桌面各自仍用 128 MiB。
- 桌面与会话入口用 `hidden=1` 从应用列表排除。双桌面镜像的 `/run/aura_res/res00.png` 至 `res37.png` 由根文件包提供。Glass 的任务栏沿用系统图标，Material 字形与壁纸使用独立资源。
- 本地原型的内置应用各有一个窗口。终端仅支持内置命令，图库用于浏览系统壁纸，记事本适用于小型文本文件，临时会话数据可能在重启后丢失。
- 在主线 `40ced75` 的内核和引导镜像上，用 Rust release 与 LLVM 交叉构建桌面、会话、终端及图形引擎。QEMU 在 UEFI、1920×1080 下验证了两种终端命令、注销后再次进入桌面、设置双向切换和图标布局恢复。未在 Linux 从零执行 `make material-iso`，也未实测 VMware 交互。

## 回归检查

1. 连续短按计算器数字键。双击同一个桌面图标应只打开一次。移动至其他图标或拖动后不得误开。
2. 点击窗口最大化按钮顶部和中部，核对箭头、边缘命中和还原后窗口位置。
3. 最大化后移动到倒数第二行，底栏应保持隐藏。触及末行后底栏合并出现，离开后收起。非最大化时应保持三段分离。
4. 检查图库的六张缩略图与打开后的原图一致，检查快速切换窗口及拖动释放。
5. 另行构建默认镜像，检查原桌面显示缩放、壁纸和应用启动。
6. 在双桌面镜像中选择另一张卡片，按 Esc 应保留原桌面。重新选择后应用，检查壁纸、图标和底栏，再按同样步骤切回。检查每次加载均有 `screen shadow buffer ready` 日志。
7. 在 Material 中将图标设为大图标，拖动一个图标，切回原版后核对位置和大小。
8. 从终端运行 `gui -1`，在设置中切到 Material，注销回终端。再运行 `gui -1` 应看到原版与 `[desktop] aura-glass`。注销后运行 `gui -2` 应看到 Material 与 `[desktop] material-3`。
9. 依次在两种风格中打开底栏的文件管理器和设置。在显示页改为 1280×720、125%，再切到 800×600，核对图标、点击位置、托盘和窗口边界。更换风格后检查显示选项，再恢复 100%。

在仓库根目录使用宿主 Rust 和 C 编译器检查输入队列、风格偏好和桌面会话，无需引导系统。

```sh
mkdir -p 编译产物
rustc --edition 2021 --test 可选源码/Material桌面/输入测试.rs -o 编译产物/material-input-test
编译产物/material-input-test
rustc --edition 2021 --test 可选源码/Material桌面/风格测试.rs -o 编译产物/material-style-test
编译产物/material-style-test
cc -std=c11 -O2 -Wall -Wextra 可选源码/Material桌面/会话测试.c -o 编译产物/material-session-test
编译产物/material-session-test
```

## 来源与许可

Rust 实现沿用 AuraOS 源码及 GPL-2.0 许可。应用绘图代码、五张程序绘制的壁纸、原创生成插画「晴岚」和交互来自贡献者的 Linux 桌面项目。拼音候选使用 [Unicode Unihan 17.0](https://www.unicode.org/reports/tr38/) 读音数据，保留 [Unicode 许可及版权声明](Unicode-LICENSE.txt)。

图标由本机 [Material Symbols Rounded](https://github.com/google/material-design-icons/tree/master/variablefont) 字体生成，该字体按 Apache-2.0 授权。可选 [Roboto](https://github.com/google/fonts/tree/main/ofl/roboto) 使用 OFL。文泉驿微米黑通过系统包提供。仓库不随附这些字体、导出字形或可启动镜像。再分发构建产物时请核对实际字体版本、授权和随附声明。
