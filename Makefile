APPLICATIONS_DIR ?= /Applications
export APPLICATIONS_DIR

BINDIR ?= $(HOME)/.local/bin
export BINDIR

.PHONY: install
install:
	bash packaging/macos/install.sh "$$APPLICATIONS_DIR"

# Link the navifast command to the installed app. Run after install.
.PHONY: install-cli
install-cli:
	bash packaging/macos/install-cli.sh "$$BINDIR"
