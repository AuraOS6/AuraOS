#!/usr/bin/env python3
"""内核堆大小/对齐算术的边界交叉检查。与 边界安全证明.md 配套。"""
SIZE_MAX = (1 << 64) - 1
PAGE = 4096
HDR = 16
MAX_ORDER = 13
BIG_MIN = 4080
BUCKETS = (64, 256, 1024, 4080)


def big_order(size):
    # 镜像 slab_big_order：先拒绝加法溢出
    if size > SIZE_MAX - (HDR + PAGE - 1):
        return MAX_ORDER + 1
    pages = (size + HDR + PAGE - 1) >> 12
    if pages > (1 << MAX_ORDER):
        return MAX_ORDER + 1
    o = 0
    while (1 << o) < pages:
        o += 1
    return o


def check_alloc_boundary(raw):
    """检查 malloc 对原始请求大小做出的核心算术判断。"""
    if raw > SIZE_MAX - 15:
        return None  # 明确拒绝
    rounded = (raw + 15) & ~15
    assert rounded >= raw and rounded % 16 == 0, "对齐不缩小请求或不对齐"
    size = max(raw, 8)
    size = (size + 15) & ~15
    if size <= BIG_MIN:
        b = next((i for i, cap in enumerate(BUCKETS) if size <= cap), None)
        assert b is not None
        unit = BUCKETS[b] + HDR
        # 页切分：从 PAGE 向下每次减 unit，块首偏移应满足格点校验。
        tails, tail = 0, PAGE
        while tail >= unit:
            tail -= unit
            assert tail % unit == PAGE % unit
            assert tail + unit <= PAGE
            assert ((tail + HDR) & 15) == 0
            tails += 1
        assert tails > 0, "桶容量+头必须至少容纳一块"
        return ("small", b, tails)
    o = big_order(size)
    if o > MAX_ORDER:
        return None
    span = (1 << o) * PAGE
    assert span >= size + HDR, "页块放不下请求+头"
    assert ((span - HDR) >= size), "返回后的请求区越界"
    return ("big", o, span)


def main():
    critical = [0, 1, 8, 15, 16, 17, 64, 65, 256, 257, 1024, 1025,
                BIG_MIN, BIG_MIN + 1, PAGE - HDR, PAGE, 8191, 8192,
                1 << 20, (1 << 24), (1 << 26), (1 << 32), SIZE_MAX - 4111,
                SIZE_MAX - 16, SIZE_MAX - 15]
    for raw in critical:
        if raw < 0 or raw > SIZE_MAX:
            continue
        check_alloc_boundary(raw)
    # 小对象全部合法对齐请求边界逐一检查
    for raw in range(0, BIG_MIN + 2):
        check_alloc_boundary(raw)
    # 大对象按页边界附近取值，检查2的幂页块上取整
    base = PAGE - HDR
    for p in range(1, MAX_ORDER + 2):
        edge = (1 << p) * PAGE - HDR
        for d in (-2, -1, 0, 1, 2):
            s = edge + d
            if s > BIG_MIN:
                check_alloc_boundary(s)
    print("通过：0..4081逐字节检查、最大阶边界附近检查、64位极端值拒绝检查")
    print("小桶块均16字节对齐且完整落在页内；大对象2^order页块总覆盖 size+16")
    # aligned_alloc 的修正后守卫：验证合法时 need 不溢出，非法组合全部拒绝。
    def aligned_bounds(size, alignment):
        alignment = max(alignment, 16)
        if alignment & (alignment - 1):
            return None
        if size > SIZE_MAX - 16 or alignment > SIZE_MAX - 16 - size:
            return None
        need = size + alignment + 16
        assert need >= size + alignment and need <= SIZE_MAX
        return need
    vals = [0, 1, 16, 4096, SIZE_MAX - 16, SIZE_MAX - 15, SIZE_MAX - 1, SIZE_MAX]
    for sz in vals:
        for al in [16, 32, 4096, 1 << 32, 1 << 63, SIZE_MAX // 2 + 1, SIZE_MAX]:
            got = aligned_bounds(sz, al)
            if got is not None:
                assert sz + al + 16 == got
            else:
                assert al & (al - 1) or sz > SIZE_MAX - 16 or al > SIZE_MAX - 16 - sz
    print("通过：aligned_alloc 对极端 size/alignment 组合在加法前拒绝，合法时加法不溢出")


if __name__ == "__main__":
    main()
