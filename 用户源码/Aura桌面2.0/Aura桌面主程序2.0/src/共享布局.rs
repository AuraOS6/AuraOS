impl 桌面 {
    fn 同步图标(&mut self, 宿主: &mut dyn 宿主) {
        self.应用.清空();
        图标池::重置();

        // 阶段 1：只收集 /run 下真实应用目录中的 .aua 完整路径。
        const 扫描上限: usize = 32;
        let mut 名称表 = [应用包::文本::<256>::空(); 扫描上限];
        let mut 名称数 = 0usize;
        {
            let mut 目录表 = [应用包::文本::<192>::空(); 24];
            let mut 目录数 = 0usize;
            宿主.枚举目录("/run", &mut |名称: &str, 是目录: bool| {
                if !是目录
                    || 目录数 >= 24
                    || matches!(名称, "Aura图形引擎2.0" | "Aura终端tty" | "Aura桌面2.0" | "Material桌面" | "aura服务")
                {
                    return;
                }
                let mut 路: 应用包::文本<192> = 应用包::文本::空();
                路.设("/run/");
                if 路.追加_str(名称) {
                    目录表[目录数] = 路;
                    目录数 += 1;
                }
            });
            for i in 0..目录数 {
                let 目录 = 目录表[i];
                let 目录名 = 目录.取().rsplit('/').next().unwrap_or("");
                let mut 本目录 = [应用包::文本::<128>::空(); 8];
                let mut 本数 = 0usize;
                宿主.枚举目录(目录.取(), &mut |名称: &str, 是目录: bool| {
                    if 是目录 || 本数 >= 8 || !名称.ends_with(".aua") {
                        return;
                    }
                    let 基 = 名称.strip_suffix(".aua").unwrap_or("");
                    if 基 == 目录名 && 本目录[本数].设(名称) {
                        本数 += 1;
                    }
                });
                for j in 0..本数 {
                    if 名称数 >= 扫描上限 {
                        break;
                    }
                    let mut 全: 应用包::文本<256> = 应用包::文本::空();
                    全.设(目录.取());
                    let _ = 全.追加('/');
                    let _ = 全.追加_str(本目录[j].取());
                    if 全.取().len() <= 255 {
                        名称表[名称数] = 全;
                        名称数 += 1;
                    }
                }
            }
        }

        // 阶段 2：解析包元数据，再把包尾图标读进图标池。
        for i in 0..名称数 {
            let 完整路径 = 名称表[i];
            let 名称 = 完整路径.取().rsplit('/').next().unwrap_or(完整路径.取());
            let 基名 = match 名称.strip_suffix(".aua") {
                Some(名) if !名.is_empty() => 名,
                _ => continue,
            };
            let 路径 = 完整路径;

            let mut 元 = 应用包::元数据::新建();
            元.包名.设(基名);
            元.显示名.设(基名);

            let mut 头缓冲 = [0u8; 4096];
            let 读 = 宿主.读文件范围(路径.取(), 0, &mut 头缓冲);
            let mut 隐藏 = false;
            if 读 >= 12 {
                if let Ok(包) = 应用包::包::解析(&头缓冲[..读]) {
                    /* hidden=1 = 内部组件/系统服务，不上桌面图标与开始菜单（不硬编码包名） */
                    if let Some(值) = 包.字段("hidden") {
                        隐藏 = 值 == "1" || 值 == "true";
                    }
                    元 = *包.元数据();
                    if 元.包名.为空() {
                        元.包名.设(基名);
                    }
                    if 元.显示名.为空() {
                        元.显示名.设(基名);
                    }
                }
            }
            if 隐藏 {
                continue;
            }

            let mut 槽 = None;
            if let Some(规格) = 元.图标资源 {
                if let Some(字节数) = 规格.字节数() {
                    let 总长 = 宿主.文件长度(路径.取()) as usize;
                    // 数据在包尾：总长 - 字节数。留一个字节余量避免误读包头。
                    if 总长 > 字节数 {
                        let 偏移 = (总长 - 字节数) as u32;
                        槽 = 图标池::读入(规格.宽, 规格.高, |缓冲| {
                            宿主.读文件范围(路径.取(), 偏移, 缓冲)
                        });
                    }
                }
            }

            let 清单 = &mut self.应用;
            if let Some(号) = 清单.登记(路径.取(), &元).号() {
                if let Some(槽) = 槽 {
                    清单.设图标槽(号, 槽);
                }
            }
        }

        let mut 记录 = [0u8; 布局容量];
        if self.状态.图标数 != 0 {
            self.编码布局(&mut 记录);
        } else if self.风格可选 {
            if let Some(路) = 布局文件() {
                let n = aura_runtime_2::读文件(&路, &mut 记录);
                if n != 布局容量 {
                    记录[0] = 0;
                }
            }
        }
        self.状态.图标数 = 0;
        {
            let 清单 = &self.应用;
            let 状态 = &mut self.状态;
            // 桌面图标先摆快捷方式目录里的应用。
            for 号 in 0..清单.用量() {
                if 状态.图标数 >= 桌面项最多 {
                    break;
                }
                let 项 = match 清单.取(号 as u32) {
                    Some(项) => 项,
                    None => continue,
                };
                let mut 图 = 桌面项::空();
                if !图.名称.设(项.显示名()) {
                    continue;
                }
                图.应用 = Some(号 as u32);
                状态.图标[状态.图标数] = 图;
                状态.图标数 += 1;
            }
            // 再补桌面文件夹里的普通文件/文件夹（新建、粘贴出来的东西要看得见）。
            宿主.枚举桌面项(&mut |名称, 是目录| {
                if 状态.图标数 >= 桌面项最多 {
                    return;
                }
                // .aua 已经作为应用图标摆过了，不能再摆一遍。
                if 名称.ends_with(".aua") {
                    return;
                }
                let mut 项 = 桌面项::空();
                if !项.名称.设(名称) {
                    return;
                }
                项.是目录 = 是目录;
                项.应用 = 清单.按名称(项.显示名());
                状态.图标[状态.图标数] = 项;
                状态.图标数 += 1;
            });
            /* 资源图标里已有、但还没有真实 .aua 的应用：先作为桌面占位图标显示。
            点击只提示暂未安装，不伪造启动成功。其中"回收站"是特殊目录项，不是应用。 */
            for 名 in 占位桌面应用 {
                if 状态.图标数 >= 桌面项最多 {
                    break;
                }
                let mut 已存在 = false;
                let mut k = 0usize;
                while k < 状态.图标数 {
                    if 状态.图标[k].显示名() == 名 {
                        已存在 = true;
                        break;
                    }
                    k += 1;
                }
                if 已存在 {
                    continue;
                }
                let mut 项 = 桌面项::空();
                if 项.名称.设(名) {
                    状态.图标[状态.图标数] = 项;
                    状态.图标数 += 1;
                }
            }
        }
        self.恢复布局(&记录);
    }
    fn 拖拽位置(&self, d: 拖拽态, p: 点) -> 点 {
        let r = self.状态.格(d.源);
        let s = self.状态.屏幕;
        点::新(
            (r.x + p.x - d.起点.x).clamp(0, s.宽.saturating_sub(r.宽) as i32),
            (r.y + p.y - d.起点.y).clamp(0, s.高.saturating_sub(r.高 + 88) as i32),
        )
    }
    fn 拖图盒(&self, d: 拖拽态, p: 点) -> 矩形 {
        let pos = self.拖拽位置(d, p);
        let n = self.状态.图标尺寸;
        矩形::新(
            pos.x + (self.状态.格(d.源).宽 - n) as i32 / 2,
            pos.y + 8,
            n,
            n,
        )
    }
    fn 放置文件(&mut self, d: 拖拽态, p: 点) {
        let s = &self.状态;
        let r = s.格(d.源);
        let want = self.拖拽位置(d, p);
        let xmax = s.屏幕.宽.saturating_sub(r.宽) as i32;
        let ymax = s.屏幕.高.saturating_sub(88 + r.高) as i32;
        let mut best = (i64::MAX, r.x, r.y);
        let mut consider = |x: i32, y: i32| {
            let x = x.clamp(0, xmax);
            let y = y.clamp(0, ymax);
            let dist = (x - want.x) as i64 * (x - want.x) as i64
                + (y - want.y) as i64 * (y - want.y) as i64;
            if (dist, x, y) >= best {
                return;
            }
            let rect = 矩形::新(x, y, r.宽, r.高);
            if !(0..s.图标数).any(|j| j != d.源 && s.格(j).相交(&rect).is_some()) {
                best = (dist, x, y);
            }
        };
        consider(want.x, want.y);
        for i in 0..s.图标数 {
            if i == d.源 {
                continue;
            }
            let q = s.格(i);
            consider(q.x - r.宽 as i32, want.y);
            consider(q.右() as i32, want.y);
            consider(want.x, q.y - r.高 as i32);
            consider(want.x, q.下() as i32);
        }
        for dx in (0..=xmax).step_by(r.宽 as usize) {
            for y in (0..=ymax).step_by(r.高 as usize) {
                consider(xmax - dx, y);
            }
        }
        self.状态.自定位置[d.源] = Some(点::新(best.1, best.2));
        self.状态.标脏();
    }
}

const 步长: usize = 名称容量 + 6;
const 布局容量: usize = 4 + 桌面项最多 * 步长;

use aura_runtime_2::风格偏好::布局文件;

impl 桌面状态 {
    fn 网格(&self, i: usize) -> 点 {
        let 高 = self.图标尺寸 + 32;
        let 行 = (self.屏幕.高.saturating_sub(104) / 高).max(1);
        点::新(
            16 + (i as u32 / 行 * (self.图标尺寸 + 36)) as i32,
            16 + (i as u32 % 行 * 高) as i32,
        )
    }
    pub fn 格(&self, i: usize) -> 矩形 {
        let p = self
            .自定位置
            .get(i)
            .copied()
            .flatten()
            .unwrap_or_else(|| self.网格(i));
        let (w, h) = (self.图标尺寸 + 36, self.图标尺寸 + 32);
        矩形::新(
            p.x.clamp(0, self.屏幕.宽.saturating_sub(w) as i32),
            p.y.clamp(0, self.屏幕.高.saturating_sub(h + 88) as i32),
            w,
            h,
        )
    }
}

impl 桌面 {
    fn 编码布局(&self, buf: &mut [u8; 布局容量]) {
        let s = &self.状态;
        buf[..4].copy_from_slice(&[1, s.图标尺寸 as u8, s.图标数 as u8, 0]);
        for (i, r) in buf[4..].chunks_exact_mut(步长).take(s.图标数).enumerate() {
            let it = &s.图标[i];
            let name = it.显示名().as_bytes();
            r[0] = name.len() as u8;
            r[1] = it.是目录 as u8;
            let pos = s.格(i);
            r[2..4].copy_from_slice(&(pos.x as u16).to_le_bytes());
            r[4..6].copy_from_slice(&(pos.y as u16).to_le_bytes());
            r[6..6 + name.len()].copy_from_slice(name);
        }
    }
    fn 保存布局(&self) -> bool {
        let Some(path) = 布局文件() else {
            return false;
        };
        let mut buf = [0; 布局容量];
        self.编码布局(&mut buf);
        aura_runtime_2::写文件(&path, &buf)
    }
    fn 恢复布局(&mut self, buf: &[u8; 布局容量]) {
        let s = &mut self.状态;
        s.自定位置 = [None; 桌面项最多];
        if buf[0] != 1 || !matches!(buf[1], 32 | 48 | 64) || buf[2] as usize > 桌面项最多 {
            return;
        }
        s.图标尺寸 = buf[1] as u32;
        let mut n = 0;
        for r in buf[4..].chunks_exact(步长).take(buf[2] as usize) {
            let len = r[0] as usize;
            if len > 名称容量 {
                continue;
            }
            if let Some(j) = (n..s.图标数).find(|&j| {
                s.图标[j].是目录 as u8 == r[1] && s.图标[j].显示名().as_bytes() == &r[6..6 + len]
            }) {
                s.图标.swap(n, j);
                s.自定位置[n] = Some(点::新(
                    u16::from_le_bytes([r[2], r[3]]) as i32,
                    u16::from_le_bytes([r[4], r[5]]) as i32,
                ));
                n += 1;
            }
        }
        self.整理图标();
    }

    fn 整理图标(&mut self) {
        let s = &mut self.状态;
        for i in 0..s.图标数 {
            for k in 0..=桌面项最多 * 2 {
                let r = s.格(i);
                if !(0..i).any(|j| s.格(j).相交(&r).is_some()) {
                    break;
                }
                s.自定位置[i] = Some(s.网格(k));
            }
        }
    }
}
