CFLAGS := $(shell cat compile_flags.txt)
SRCS = $(wildcard *.c)
BINS = $(SRCS:%.c=bin/%)

all: $(BINS)

bin/%: %.c
	@mkdir -p bin
	$(CC) $(CFLAGS) -o $@ $<

clean:
	rm -rf bin
