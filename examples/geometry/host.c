#include "geometry.h"
#include <assert.h>
#include <stdio.h>

int main(void) {
    assert(rect_area(13, 17) == 221);
    assert(rect_area(70000, 70000) == UINT64_C(4900000000));
    puts("C ABI OK");
    return 0;
}
