// 先读宿主 math.h，再给 libm_dbl 的三角函数内核加前缀。
// glibc 对 __sin、__cos 和 __tan 的声明与 musl 内部实现参数不同。
#include <math.h>
#define __sin aura_kernel_sin
#define __cos aura_kernel_cos
#define __tan aura_kernel_tan
