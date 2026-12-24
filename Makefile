# hum28r - a console login, in Rust
#
#   make                  build (cargo)
#   make install          install the programs (as root)
#   make uninstall        remove them again (as root)
#   make service          put hum28r on TTY with your init (as root)
#   make unservice        take it off again

PREFIX = /usr/local
BINDIR = $(PREFIX)/bin
TTY    = tty2
BIN    = hum28r-tty hum28r hum28r-login hum28r-session

all:
	cargo build --release

install:
	test -x target/release/hum28r || { echo "run make first, as yourself"; exit 1; }
	install -d $(DESTDIR)$(BINDIR)
	cd target/release && install -m755 $(BIN) $(DESTDIR)$(BINDIR)

uninstall:
	cd $(DESTDIR)$(BINDIR) && rm -f $(BIN)

service:
	BINDIR=$(BINDIR) ./service.sh install $(TTY)

unservice:
	BINDIR=$(BINDIR) ./service.sh remove $(TTY)

test:
	cargo test --release

clean:
	cargo clean

.PHONY: all install uninstall service unservice test clean
