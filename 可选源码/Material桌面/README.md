# Material 桌面原型

本目录是可选的 Material 桌面原型源码（`可选源码/Material桌面/`），不影响默认构建与默认 ISO。

这是一个可选的 Rust 用户态桌面。默认构建仍使用主线的液态玻璃桌面。Material 运行时也接入主线的液态玻璃接口，仅显式请求该材质的节点使用这一效果。原型尝试把启动器、三段式底栏、文件管理和窗口操作组合到同一桌面中。最大化时底栏自动隐藏，指针到达屏幕最下面一行后再显示。

![Material 原型的启动器，1920×1080 后台启动实测](截图.png)

## 切换桌面风格

使用 `make material-iso` 生成的双桌面镜像，首次启动使用原版桌面（默认主题为 Liquid Glass）。原版的浅色、深色和液态玻璃仍可在“外观主题”中选择。打开 **设置 → 个性 → 桌面风格**，选择 **Material 3**，再点 **应用并切换**。在 Material 3 中可按相同步骤切回 Liquid Glass。单击卡片只改变选择，按 Esc 取消。

- 切换会重新加载桌面并关闭桌面窗口，请先保存文件。内核无需重启。
- 两套桌面分别保存外观和壁纸。Material 使用 `material-settings.json` 和 `material-wallpaper.cfg`，避免覆盖原版桌面的三种主题、音量、亮度与壁纸配置。
- 偏好写入家目录下的 `desktop-style.cfg`。系统以纯内存方式运行时，关机或重启会丢失选择。在可持久化的家目录中，下次启动会读取保存的风格。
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

输出为 `编译产物/AuraOS-Material.iso`。镜像包含默认桌面、Material 桌面和会话程序，保留 `编译产物/AuraOS.iso`。两种镜像共用打包暂存目录，请分别构建。默认桌面沿用 `make`。

## 实现与边界

- 准备脚本把主线 Cargo 工作区的源文件复制到编译产物中，再应用本目录的覆盖文件。在该目录生成字形、图标和六张壁纸的缩略图。公共图形引擎只增加一行像素的合成接口，窗口层增加最大化状态查询。
- 共享图像解码、内核、应用 ABI 和默认打包流程沿用主线。原型有独立的桌面与运行时实现，仍需与主线显示缩放及设置逻辑进一步整合。希望后续按组件缩减重复代码。
- 本地原型的内置应用各有一个窗口。终端仅支持内置命令，图库用于浏览系统壁纸，记事本适用于小型文本文件，临时会话数据可能在重启后丢失。
- 主线 91de67b 的默认桌面与原型均通过 Rust release 构建。用 LLVM 交叉链接原型，再将桌面包、两组壁纸和启动配置放进上游同一提交的 ISO 副本，保留内核与其他程序。QEMU 在 UEFI、1920×1080 下进入 CPL3，实测启动器、文件管理、窗口最大化和底栏末行触发。软件模拟下过渡会变慢，未据此评估帧率。Linux 上从零执行 make material-iso 以及 VMware 交互仍待验证。

双桌面交叉构建测试沿用上述版本的原始内核。在 1920×1080 下从设置切换 Liquid Glass → Material 3 → Liquid Glass，三次桌面加载均启用绘图后备缓冲。原版的 20 张壁纸按每包 10 张归档，减少引导标签数量。此版本的内核启动日志显示第二个壁纸包超过预留暂存区，使用内核的物理地址回退路径。未逐张验证原版壁纸。

## 回归检查

1. 连续短按计算器数字键。双击同一个桌面图标应只打开一次。移动至其他图标或拖动后不得误开。
2. 点击窗口最大化按钮顶部和中部，核对箭头、边缘命中和还原后窗口位置。
3. 最大化后移动到倒数第二行，底栏应保持隐藏。触及末行后底栏合并出现，离开后收起。非最大化时应保持三段分离。
4. 检查图库的六张缩略图与打开后的原图一致，检查快速切换窗口及拖动释放。
5. 另行构建默认镜像，检查原桌面显示缩放、壁纸和应用启动。
6. 在双桌面镜像中选择另一张卡片，按 Esc 应保留原桌面。重新选择后应用，检查壁纸、图标和底栏，再按同样步骤切回。检查每次加载均有 `screen shadow buffer ready` 日志。

队列单元测试可在仓库根目录用宿主 Rust 执行，无需引导系统。

```sh
mkdir -p 编译产物
rustc --edition 2021 --test 可选源码/Material桌面/输入测试.rs -o 编译产物/material-input-test
编译产物/material-input-test
```

## 来源与许可

Rust 实现沿用 AuraOS 源码及 GPL-2.0 许可。应用绘图代码、五张程序绘制的壁纸、原创生成插画「晴岚」和交互来自贡献者的 Linux 桌面项目。拼音候选使用 [Unicode Unihan 17.0](https://www.unicode.org/reports/tr38/) 读音数据，保留 [Unicode 许可及版权声明](Unicode-LICENSE.txt)。

图标由本机 [Material Symbols Rounded](https://github.com/google/material-design-icons/tree/master/variablefont) 字体生成，该字体按 Apache-2.0 授权。可选 [Roboto](https://github.com/google/fonts/tree/main/ofl/roboto) 使用 OFL。文泉驿微米黑通过系统包提供。仓库不随附这些字体、导出字形或可启动镜像。再分发构建产物时请核对实际字体版本、授权和随附声明。
