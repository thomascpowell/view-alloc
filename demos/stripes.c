#include <malloc.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

#define PAGES 512
#define PERIOD 128
#define WIDTH 48
#define SHIFT 8
#define STEPS 64
#define STEP_US 100000

#define PAGE_SIZE 4096

int main(void) {
  printf("pid %d\n", getpid());
  sleep(10);

  mallopt(M_MMAP_THRESHOLD, 128 * 1024);

  for (;;) {
    volatile char *pages = malloc(PAGES * PAGE_SIZE);

    // touch bands of pages, shifting them each step
    for (int step = 0; step < STEPS; step++) {
      for (int i = 0; i < PAGES; i++)
        if ((i + step * SHIFT) % PERIOD < WIDTH)
          pages[i * PAGE_SIZE] = 1;
      usleep(STEP_US);
    }

    // gap in the heatmap while unmapped
    free((char *)pages);
    sleep(1);
  }
}
