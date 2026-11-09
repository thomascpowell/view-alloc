#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define PAGES 256
#define WINDOW 32
#define STEPS 16

#define PAGE_SIZE 4096

void read_range(int left, int right, char *pages[]) {
  for (int i = left; i < right; i++)
    printf("%s\n", pages[i]);
}

void write_range(int left, int right, char *pages[]) {
  for (int i = left; i < right; i++)
    strcpy(pages[i], "test");
}

int main(void) {
  static char *pages[PAGES];
  printf("pid %d\n", getpid());
  sleep(10);

  for (int i = 0; i < PAGES; i++) {
    pages[i] = malloc(PAGE_SIZE);
    memset(pages[i], 0, PAGE_SIZE);
  }

  for (int step = STEPS - 1; step >= 0; step--) {
    int left = step * (PAGES - WINDOW) / (STEPS - 1);
    int right = left + WINDOW;
    write_range(left, right, pages);
    sleep(1);
  };

  for (int step = 0; step < STEPS; step++) {
    int left = step * (PAGES - WINDOW) / (STEPS - 1);
    int right = left + WINDOW;
    read_range(left, right, pages);
    sleep(1);
  };
}
