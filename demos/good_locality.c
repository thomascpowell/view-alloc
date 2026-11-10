#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

#define N 1000

long *test[N];

int main(void) {
  static long *hot[N];
  printf("pid %d\n", getpid());
  sleep(10);

  // same objects as bad_locality 
  // but the hot ones are packed together
  for (int i = 0; i < N; i++) {
    hot[i] = malloc(sizeof(long));
    *hot[i] = 0;
  }
  for (int i = 0; i < N; i++)
    test[i] = malloc(4096);

  for (;;)
    (*hot[rand() % (N / 10)])++;
}
