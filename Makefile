# Local development. Each long-running target wants its own terminal:
#
#   make server     local SpacetimeDB
#   make publish    build + upload the module (again after changing server/ or sim/)
#   make client     desktop client      |  make web   browser client
#   make sandbox    every screen with made-up data, no server (design work;
#                   in the browser: make web, then open /?sandbox)
#
# Without a model API key the module hands every prompt the example bot. To
# have a model write the bots, publish with one (see README):
#
#   make publish ANTHROPIC_API_KEY=...      or OPENAI_API_KEY=...

DB        ?= promptnite
STDB_ADDR ?= 127.0.0.1:3210

.PHONY: server publish bindings client sandbox web web-release test

server:
	spacetime start --listen-addr $(STDB_ADDR)

publish:
	spacetime publish $(DB) --yes

# Regenerate bindings/ after changing tables or reducers in server/. The
# generator formats in its own style; `cargo fmt` brings it back to ours, which
# is what is committed and what CI compares against.
bindings:
	spacetime generate --lang rust --out-dir bindings/src/module_bindings --module-path server --yes
	cargo fmt -p promptnite-bindings

client:
	PROMPTNITE_URI=http://$(STDB_ADDR) PROMPTNITE_DB=$(DB) cargo run -p promptnite

sandbox:
	cargo run -p promptnite -- --sandbox

# Needs `cargo install --locked trunk`. Serves http://127.0.0.1:8080
web:
	cd client && trunk serve

# Relative paths, so client/dist also works from a subfolder (itch.io).
web-release:
	cd client && trunk build --release --public-url ./

test:
	cargo test
