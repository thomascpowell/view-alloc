#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

#define N 1000

long *test[N];

int main(void) {
  static long *hot[N];
  printf("pid %d\n", getpid());
  sleep(10);

  for (int i = 0; i < N; i++) {
    hot[i] = malloc(sizeof(long));
    *hot[i] = 0;
    test[i] = malloc(4096);
  }

  for (;;)
    (*hot[rand() % (N / 10)])++;
}
