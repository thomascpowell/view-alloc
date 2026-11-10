#include <linux/bpf.h>
#include <linux/types.h>
#include <stddef.h>

#include <bpf/bpf_helpers.h>
#include <bpf/bpf_tracing.h>
#include <linux/ptrace.h>

#include "view_alloc.h"

struct alloc_ctx {
  __u64 size;
  __u64 old_ptr;
  __u64 caller;
};

struct {
  __uint(type, BPF_MAP_TYPE_HASH);
  __uint(max_entries, 1024);
  __type(key, __u64);
  __type(value, struct alloc_ctx);
} alloc_ctx_map SEC(".maps");

struct {
  __uint(type, BPF_MAP_TYPE_RINGBUF);
  __uint(max_entries, 1 << 22);
} events SEC(".maps");

static __always_inline __u64 caller_addr(struct pt_regs *ctx) {
  __u64 ret = 0;
  bpf_probe_read_user(&ret, sizeof(ret), (void *)PT_REGS_SP(ctx));
  return ret;
}

static __always_inline void emit(__u32 kind, __u64 ptr, __u64 old_ptr,
                                 __u64 size, __u64 caller) {
  struct raw_event *e = bpf_ringbuf_reserve(&events, sizeof(*e), 0);
  if (!e)
    return;

  e->ts = bpf_ktime_get_ns();
  e->ptr = ptr;
  e->old_ptr = old_ptr;
  e->size = size;
  e->caller = caller;
  e->kind = kind;
  bpf_ringbuf_submit(e, 0);
}

static __always_inline void enter(size_t size, __u64 old_ptr,
                                  struct pt_regs *ctx) {
  __u64 pid_tgid = bpf_get_current_pid_tgid();
  struct alloc_ctx ac = {
      .size = size,
      .old_ptr = old_ptr,
      .caller = caller_addr(ctx),
  };
  bpf_map_update_elem(&alloc_ctx_map, &pid_tgid, &ac, BPF_ANY);
}

static __always_inline void leave(__u32 kind, void *ret) {
  __u64 pid_tgid = bpf_get_current_pid_tgid();
  struct alloc_ctx *ac = bpf_map_lookup_elem(&alloc_ctx_map, &pid_tgid);
  if (!ac || !ret)
    return;

  emit(kind, (__u64)ret, ac->old_ptr, ac->size, ac->caller);
  bpf_map_delete_elem(&alloc_ctx_map, &pid_tgid);
}

SEC("uprobe")
int BPF_UPROBE(malloc_enter, size_t size) {
  enter(size, 0, ctx);
  return 0;
}

SEC("uretprobe")
int BPF_URETPROBE(malloc_exit, void *ret) {
  leave(KIND_MALLOC, ret);
  return 0;
}

SEC("uprobe")
int BPF_UPROBE(calloc_enter, size_t nmemb, size_t size) {
  enter(nmemb * size, 0, ctx);
  return 0;
}

SEC("uretprobe")
int BPF_URETPROBE(calloc_exit, void *ret) {
  leave(KIND_CALLOC, ret);
  return 0;
}

SEC("uprobe")
int BPF_UPROBE(realloc_enter, void *ptr, size_t size) {
  enter(size, (__u64)ptr, ctx);
  return 0;
}

SEC("uretprobe")
int BPF_URETPROBE(realloc_exit, void *ret) {
  leave(KIND_REALLOC, ret);
  return 0;
}

SEC("uprobe")
int BPF_UPROBE(free_enter, void *ptr) {
  if (ptr)
    emit(KIND_FREE, (__u64)ptr, 0, 0, caller_addr(ctx));
  return 0;
}

char LICENSE[] SEC("license") = "GPL";
