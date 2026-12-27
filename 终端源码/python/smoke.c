#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern int aura_python_exec(const char *, const char *, size_t, void *, size_t);

static char output[2048];
static size_t used;

void aura_python_output(const char *s, size_t len) {
    assert(used + len < sizeof(output));
    memcpy(output + used, s, len);
    used += len;
    output[used] = 0;
}

static void check(const char *code, int status, const char *expected) {
    used = 0;
    output[0] = 0;
    void *heap = malloc(512 * 1024);
    assert(heap);
    int result = aura_python_exec("test.py", code, strlen(code), heap, 512 * 1024);
    free(heap);
    if (result != status || !strstr(output, expected)) {
        fprintf(stderr, "status=%d, output=%s\n", result, output);
        exit(1);
    }
}

int main(void) {
    check("x = 7\nprint(x * 6)", 0, "42\n");
    check("print(x)", 1, "NameError");
    check("if :", 1, "SyntaxError");
    check("print(1 // 0)", 1, "ZeroDivisionError");
    check("import gc\nx = [i*i for i in range(10)]\ngc.collect()\nprint(sum(x))", 0, "285\n");
    check("print('你好', 2 ** 70)", 0, "你好 1180591620717411303424");
    puts("AuraOS MicroPython smoke tests passed");
    return 0;
}
