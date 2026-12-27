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

static const char *lines[] = {
    "x = 1.25", "x * 2", "def twice(v):", "    return v * 2", "",
    "1 / 0", "twice(x + 1)", "exit()"
};
static size_t next_line;
int aura_python_read(char *line, int capacity) {
    if (next_line == sizeof(lines) / sizeof(*lines)) return -1;
    int n = snprintf(line, capacity, "%s", lines[next_line++]);
    assert(n >= 0 && n < capacity);
    return n;
}

static void check(const char *code, int status, const char *expected) {
    used = 0;
    output[0] = 0;
    void *heap = malloc(512 * 1024);
    assert(heap);
    int result = aura_python_exec("test.py", code, code ? strlen(code) : 0, heap, 512 * 1024);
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
    check("print(7 / 2, 1.25 + 0.5, 2.5 ** 2)", 0, "3.5 1.75 6.25");
    check("import math\nprint(math.sqrt(2.25), math.floor(-1.2), math.sin(0.0))", 0, "1.5 -2 0.0");
    check("import math\nprint(math.isnan(float('nan')))", 0, "True");
    check(NULL, 0, "4.5\n");
    assert(strstr(output, ">>> ") && strstr(output, "... "));
    assert(strstr(output, "2.5\n") && strstr(output, "ZeroDivisionError"));
    check(NULL, 0, ">>> ");  // EOF
    puts("AuraOS MicroPython smoke tests passed");
    return 0;
}
