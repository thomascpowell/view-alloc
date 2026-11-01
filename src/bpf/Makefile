CLANG ?= clang
CFLAGS := $(shell cat compile_flags.txt)

all: bin/ra.bpf.o

bin/ra.bpf.o: ra.bpf.c ra.h
	@mkdir -p bin
	$(CLANG) $(CFLAGS) -o $@ $<

clean:
	rm -rf bin

.PHONY: all clean
