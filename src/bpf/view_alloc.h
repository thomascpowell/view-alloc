#ifndef VIEW_ALLOC_H
#define VIEW_ALLOC_H

#include <linux/types.h>

enum kind {
  KIND_NONE = 0,
  KIND_MALLOC = 1,  // ptr = malloc(size)
  KIND_FREE = 2,    // free(ptr), size = 0
  KIND_CALLOC = 3,  // ptr = calloc(n, m), size = n * m
  KIND_REALLOC = 4, // ptr = realloc(old_ptr, size)
};

struct raw_event {
  __u64 ts;      // bpf_ktime_get_ns(), CLOCK_MONOTONIC ns
  __u64 ptr;     // returned pointer, or freed pointer for KIND_FREE
  __u64 old_ptr; // KIND_REALLOC only, else 0
  __u64 size;    // requested bytes, 0 for KIND_FREE
  __u64 caller;  // return address into the traced program
  __u32 kind;    // enum kind
};

#endif
