#!/usr/bin/env python3
"""内核堆 slab 空闲链的有限状态穷举验证。

这是对“正常分配/释放协议”的机器可检查证明起点，不是对整个 C 实现的证明。
模型对应 内核堆.c：一块 page 被切为 N 个等大 slab 块，空闲块通过 next 单链
连接；alloc 从链头取一块，free 校验块处于已分配态后压回链头。

已建模：分配、释放、double-free（被拒绝且状态不变）。
未建模：真实地址、魔数损坏、任意野指针、整数溢出、并发抢占、C 未定义行为；
这些性质需要下一阶段的 C 契约/精化证明。
"""
from collections import deque
from dataclasses import dataclass
from itertools import count
import sys

FREE = 0
ALLOC = 1
N = int(sys.argv[1]) if len(sys.argv) > 1 else 6


@dataclass(frozen=True)
class State:
    status: tuple
    nxt: tuple
    head: int


def initial(n=N):
    status = (FREE,) * n
    nxt = tuple(i - 1 for i in range(n))  # 与 C 从页尾向前挂链等价
    return State(status, nxt, n - 1)


def alloc(s: State):
    if s.head < 0:
        return s, False
    i = s.head
    st = list(s.status)
    assert st[i] == FREE
    st[i] = ALLOC
    return State(tuple(st), s.nxt, s.nxt[i]), True


def free(s: State, i: int):
    # 对应 free_locked：只有 SMALL 魔数（已分配）才入链；FREE 魔数的
    # second free 只计数拒绝，不修改链。越界/错位由前置格点校验排除。
    if i < 0 or i >= len(s.status) or s.status[i] != ALLOC:
        return s, False
    st = list(s.status)
    st[i] = FREE
    nxt = list(s.nxt)
    nxt[i] = s.head
    return State(tuple(st), tuple(nxt), i), True


def walk_free_list(s: State):
    seen = []
    marks = set()
    p = s.head
    while p >= 0:
        assert 0 <= p < len(s.status), "链指针越界"
        assert p not in marks, "空闲链出现环或重复节点"
        assert s.status[p] == FREE, "空闲链包含已分配块"
        marks.add(p)
        seen.append(p)
        p = s.nxt[p]
    return seen


def check(s: State):
    free_blocks = {i for i, v in enumerate(s.status) if v == FREE}
    chain = walk_free_list(s)
    allocated = sum(v == ALLOC for v in s.status)
    assert sorted(chain) == sorted(free_blocks), "空闲链与空闲集合不守恒"
    assert len(set(chain)) == len(chain), "一个空闲块被挂链两次"
    assert len(chain) + allocated == len(s.status), "块数不守恒"
    assert all(v in (FREE, ALLOC) for v in s.status), "非法块状态"


def main():
    start = initial()
    check(start)
    q, serial = deque([start]), count()
    ids = {start: next(serial)}
    edges = 0
    while q:
        s = q.popleft()
        check(s)
        for i in range(N + 1):  # 含一个越界释放
            for move in (lambda s, i=i: alloc(s), lambda s, i=i: free(s, i)):
                t, _ = move(s)
                check(t)
                edges += 1
                if t not in ids:
                    ids[t] = next(serial)
                    q.append(t)
    print(f"N={N} 块，穷举可达状态={len(ids)}，转移={edges}")
    print("所有可达状态均满足：空闲链无环/无重复、链集合等于空闲集合、已分配与空闲计数守恒")
    print("alloc/free/double-free/越界释放的合法路径不破坏不变量")


if __name__ == "__main__":
    main()
