# 桌面拼音与 Material 3 候选栏

适用于 AuraOS 2.0 桌面输入链路。系统启动后默认英文。按 Esc 下方的反引号键切换中英文，该键由输入法占用。中文待输入时可点击“中”退出。当前桌面事件入口没有传递修饰键状态。

- 小写全拼，ü 写作 v。空格或回车选当页首项，1 到 5 或鼠标点击选词，减号和等号翻页。
- 退格修改，Esc 取消。点击面板外或切换焦点时清空预编辑。输入 nihaozhongguo 后连续按两次空格可分段提交“你好”“中国”。
- 最长 24 个字母。按词频和少量手工优先项排序，多音词按默认读音生成并补充部分例外。没有联网、用户学习、整句语言模型或光标位置跟随。候选栏位于 Dock 上方。终端和登录界面不在本改动范围内。
- 桌面入口启用 Cargo 特性 legacy-input 即可直通原字符，不占用反引号。运行时仍保留每轮只取一个字符的漏字修复。

## 构建与验证

使用 make desktop 和 make builtin-apps 构建桌面和独立包。镜像将输入法安装到 /run/输入法/输入法.aua，独立窗口用于试打，桌面直接复用同一输入法库，不需要后台进程。查词依赖同一次构建生成的 /run/aura系统服务/拼音服务.aua，须与新版内核一起部署。宿主机可在此目录执行以下命令。preview.rs 用简化画布记录实际面板的绘制调用，字体和光栅效果以系统内显示为准。

```sh
rustc --edition 2021 --test preview.rs -o ime-tests
./ime-tests
rustc --edition 2021 preview.rs -o preview
./preview > preview.svg
```

系统内建议检查记事本、桌面搜索以及文件改名。分别验证连续按键、翻页、点击选词、切换窗口、深浅主题和显示缩放。

## 来源与再生成

移植 [LVGL v9.3.0 的 lv_ime_pinyin](https://github.com/lvgl/lvgl/blob/v9.3.0/src/others/ime/lv_ime_pinyin.c) 的前缀查找与候选分页思路，使用其默认字表。Rust 实现用二分查找替代线性匹配，使用 Aura 原生画布和事件，不链接 LVGL C 运行库。补充 [pinyin-data 0.16.2](https://github.com/mozillazg/pinyin-data) 的读音和 [jieba v0.42.1](https://github.com/fxsjy/jieba/blob/v0.42.1/jieba/dict.txt) 的常用词频。三份 MIT 许可按此顺序保存在 LICENSES.txt。

构建不依赖 Node 或网络。仅更新字典时用 Node.js 20 以上版本执行以下命令，输入文件 SHA-256 按参数顺序列出。

```sh
node generate.mjs lv_ime_pinyin.c pinyin.txt dict.txt > 词典.rs
```

- 7C69ED3AB9A23B0EB4FFFF23F3475242CD990C69D065BE27B9C912C84E397212
- 5242BB4FB1EFE352A9EEDA8276C00CB6A503560F2C4A579382E9E2691E9846DC
- 7197C3211DDD98962B036CDF40324D1EA2BFAA12BD028E68FAA70111A88E12A8
