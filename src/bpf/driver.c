#define _GNU_SOURCE // dl_iterate_phdr, struct dl_phdr_info

#include <errno.h>
#include <libgen.h>
#include <link.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include <bpf/bpf.h>
#include <bpf/libbpf.h>

#include "ra.h"

// A demo driver written in C

static volatile sig_atomic_t stop;

static void on_sigint(int sig) { stop = 1; }

static const char *kind_name(__u32 kind) {
  switch (kind) {
  case KIND_MALLOC:
    return "malloc";
  case KIND_FREE:
    return "free";
  case KIND_CALLOC:
    return "calloc";
  case KIND_REALLOC:
    return "realloc";
  default:
    return "?";
  }
}

static int handle_event(void *ctx, void *data, size_t size) {
  const struct event *e = data;

  printf("%-8s ts=%-15llu ptr=%#-14llx old_ptr=%#-14llx size=%-8llu "
         "caller=%#llx\n",
         kind_name(e->kind), e->ts, e->ptr, e->old_ptr, e->size, e->caller);
  return 0;
}

static void attach(struct bpf_object *obj, const char *prog_name, pid_t pid,
                   const char *binary_path, const char *func_name,
                   bool retprobe) {
  struct bpf_program *prog = bpf_object__find_program_by_name(obj, prog_name);
  LIBBPF_OPTS(bpf_uprobe_opts, opts, .func_name = func_name,
              .retprobe = retprobe);

  if (!prog) {
    fprintf(stderr, "missing program %s\n", prog_name);
    exit(1);
  }
  if (!bpf_program__attach_uprobe_opts(prog, pid, binary_path, 0, &opts)) {
    fprintf(stderr, "failed to attach %s to %s\n", prog_name, func_name);
    exit(1);
  }
}

static int find_libc_cb(struct dl_phdr_info *info, size_t size, void *data) {
  if (!info->dlpi_name || !strstr(info->dlpi_name, "libc.so"))
    return 0;
  *(const char **)data = info->dlpi_name;
  return 1;
}

static const char *libc_path(void) {
  const char *path = NULL;

  dl_iterate_phdr(find_libc_cb, &path);
  if (!path) {
    fprintf(stderr, "failed to locate libc in process maps\n");
    exit(1);
  }
  return path;
}

static const char *bpf_obj_path(void) {
  static char exe[4096];
  static char path[4096];
  ssize_t n = readlink("/proc/self/exe", exe, sizeof(exe) - 1);
  if (n < 0) {
    perror("readlink /proc/self/exe");
    exit(1);
  }
  exe[n] = '\0';
  snprintf(path, sizeof(path), "%s/ra.bpf.o", dirname(exe));
  return path;
}

static void workload(void) {
  void *a = malloc(64);
  void *b = calloc(4, 32);
  void *c = realloc(a, 128);
  free(b);
  free(c);
}

int main(void) {
  struct bpf_object *obj;
  struct bpf_map *events_map;
  struct ring_buffer *rb;
  pid_t pid = getpid();
  int err;

  const char *obj_path = bpf_obj_path();

  obj = bpf_object__open_file(obj_path, NULL);
  if (!obj) {
    fprintf(stderr, "failed to open %s\n", obj_path);
    return 1;
  }

  err = bpf_object__load(obj);
  if (err) {
    fprintf(stderr, "failed to load bpf object: %d\n", err);
    return 1;
  }

  const char *libc = libc_path();

  attach(obj, "malloc_enter", pid, libc, "malloc", false);
  attach(obj, "malloc_exit", pid, libc, "malloc", true);
  attach(obj, "calloc_enter", pid, libc, "calloc", false);
  attach(obj, "calloc_exit", pid, libc, "calloc", true);
  attach(obj, "realloc_enter", pid, libc, "realloc", false);
  attach(obj, "realloc_exit", pid, libc, "realloc", true);
  attach(obj, "free_enter", pid, libc, "free", false);

  events_map = bpf_object__find_map_by_name(obj, "events");
  rb = ring_buffer__new(bpf_map__fd(events_map), handle_event, NULL, NULL);
  if (!rb) {
    fprintf(stderr, "failed to open ring buffer\n");
    return 1;
  }

  signal(SIGINT, on_sigint);
  printf("pid %d, tracing self; ctrl-c to stop\n", pid);

  workload();

  while (!stop) {
    err = ring_buffer__poll(rb, 100);
    if (err < 0 && err != -EINTR)
      break;
  }

  ring_buffer__free(rb);
  bpf_object__close(obj);
  return 0;
}
