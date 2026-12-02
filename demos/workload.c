#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include <unistd.h>

#define SLOTS 2048
#define MIN_LEN 512
#define MAX_LEN 2048
#define ROUNDS 4000
#define CHURN 4
#define TOUCH_PASSES 256

static uint64_t rng_state = 0x1ULL;

static uint64_t next_u64(void) {
  uint64_t x = rng_state;
  x ^= x << 13;
  x ^= x >> 7;
  x ^= x << 17;
  rng_state = x;
  return x;
}

static size_t next_len(void) {
  return MIN_LEN + (next_u64() % (MAX_LEN - MIN_LEN + 1));
}

static uint64_t *alloc_buf(size_t len) {
  uint64_t *buf = malloc(len * sizeof(uint64_t));
  if (!buf) {
    perror("malloc");
    exit(1);
  }
  for (size_t i = 0; i < len; i++)
    buf[i] = next_u64();
  return buf;
}

static double now_sec(void) {
  struct timespec ts;
  clock_gettime(CLOCK_MONOTONIC, &ts);
  return ts.tv_sec + ts.tv_nsec * 1e-9;
}

int main(void) {
  static uint64_t *slots[SLOTS];
  static size_t lens[SLOTS];

  printf("pid %d\n", getpid());
  fflush(stdout);

  double t0 = now_sec();

  for (int i = 0; i < SLOTS; i++) {
    lens[i] = next_len();
    slots[i] = alloc_buf(lens[i]);
  }

  for (int r = 0; r < ROUNDS; r++) {
    // replace a batch of heap buffers
    for (int c = 0; c < CHURN; c++) {
      int idx = next_u64() % SLOTS;
      free(slots[idx]);
      lens[idx] = next_len();
      slots[idx] = alloc_buf(lens[idx]);
    }

    // update random buffers in the working set
    for (int p = 0; p < TOUCH_PASSES; p++) {
      int idx = next_u64() % SLOTS;
      volatile uint64_t *buf = slots[idx];
      size_t len = lens[idx];
      for (size_t i = 0; i < len; i++)
        buf[i] = (buf[i] * 111222333444ULL) ^ i;
    }
  }

  for (int i = 0; i < SLOTS; i++)
    free(slots[i]);

  double elapsed = now_sec() - t0;
  printf("elapsed %.4fs\n", elapsed);
  return 0;
}
