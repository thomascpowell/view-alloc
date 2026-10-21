#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

#define N 10000

int main(void) {
  static long *hot[N];
  printf("pid %d\n", getpid());
  sleep(3);

  for (int i = 0; i < N; i++) {
    hot[i] = malloc(sizeof(long));
    *hot[i] = 0;
    malloc(4096);
  }

  for (;;)
    (*hot[rand() % (N / 10)])++;
}
