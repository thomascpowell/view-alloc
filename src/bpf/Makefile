CLANG ?= clang
CFLAGS := $(shell cat compile_flags.txt)

all: bin/view_alloc.bpf.o

bin/view_alloc.bpf.o: view_alloc.bpf.c view_alloc.h
	@mkdir -p bin
	$(CLANG) $(CFLAGS) -o $@ $<

clean:
	rm -rf bin

.PHONY: all clean
