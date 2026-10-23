CLANG ?= clang
CC ?= cc

BASE_CFLAGS := $(shell cat compile_flags.txt)

BPF_CFLAGS := $(BASE_CFLAGS) -target bpf -c
CFLAGS := $(BASE_CFLAGS)
LDLIBS := -lbpf -lelf -lz

all: bin/ra.bpf.o bin/driver

bin/ra.bpf.o: ra.bpf.c ra.h
	@mkdir -p bin
	$(CLANG) $(BPF_CFLAGS) -o $@ $<

bin/driver: driver.c ra.h
	@mkdir -p bin
	$(CC) $(CFLAGS) -o $@ $< $(LDLIBS)

clean:
	rm -rf bin

.PHONY: all clean
