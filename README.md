<img src="assets/icon.svg" width="64" height="64" alt="">

# promptnite

An arena game where you don't control your bot — your agent does. Each round
you write a prompt, your agent writes the bot's Lua, and the bots fight it out.

Built with [Bevy](https://bevy.org) and [SpacetimeDB](https://spacetimedb.com).
The idea, rules and architecture are in [docs/GAME_DESIGN.md](docs/GAME_DESIGN.md).

## Setup

- Rust (see `rust-version` in `Cargo.toml`) with the wasm target:
  `rustup target add wasm32-unknown-unknown`
- [SpacetimeDB CLI](https://spacetimedb.com/install) 2.15
- For the browser build: `cargo install --locked trunk`

## Run

Each in its own terminal:

```sh
make server    # local SpacetimeDB on 127.0.0.1:3210
make publish   # build and upload the module (repeat after changing server/ or sim/)
make client    # desktop client
make web       # browser client on http://127.0.0.1:8080
```

When the client opens, enter a name and a room id. Everyone who enters the
same room id plays together, up to four players; whoever got there first owns the room and sets
the match length and whether the house bot fights, and can put teleporters on the roof: a bot
that gets onto one comes out of the next. Alone, you fight the house
bot. For a second player open another browser tab or start another desktop
client and enter the same room id.

Published like this, there is no agent: every prompt gets the built-in example
bot, which is enough to try the game loop.

## The agent

Real bots are written by a model. The module calls it itself
(`server/src/agent.rs`), checks the script that comes back and only then marks
the player ready. All it needs is an API key, given when the module is
published:

```sh
make publish ANTHROPIC_API_KEY=<key>   # or OPENAI_API_KEY=<key>
```

| Setting | |
| --- | --- |
| `ANTHROPIC_API_KEY` or `OPENAI_API_KEY` | The model that writes the bots. Defaults to `claude-haiku-5-5` or `gpt-6-luna` |
| `PROMPTNITE_PROVIDER` | `anthropic` or `openai`, when both keys are set |
| `PROMPTNITE_MODEL` | Any other model of that provider |
| `OPENAI_BASE_URL` | Another service that speaks the OpenAI Chat Completions format |

A model call may take up to a minute. SpacetimeDB runs a limited number of
them at once (as many as the host has CPU cores, unless configured otherwise),
and the rest wait their turn.

## Logging

The module logs what happens (joins, prompts, model calls, matches) with the
ids that go with it: `job_id`, `room_id`, `player_id`. Read it with
`spacetime logs promptnite`, or on the database's page on spacetimedb.com.
Prompts are not logged, only their length. The client logs to its own console.

## CI and deploys

Pull requests run [CI](.github/workflows/ci.yml): formatting, clippy and tests,
the module build (and that `bindings/` matches it) and the browser build.

Every push to `main` runs the same checks and then
[deploys](.github/workflows/deploy.yml): the module to SpacetimeDB and the
browser client to [itch.io](https://itch.io),
built with the hosted database as its default. A module change that would lose
data is not published; do that one by hand.

The itch.io game page has to exist before the first deploy. After that first
upload, edit the page once: set the kind of project to HTML and tick "This
file will be played in the browser" on the uploaded file.

Repository secrets (Settings → Secrets and variables → Actions):

| Secret | |
| --- | --- |
| `SPACETIMEDB_TOKEN` | Who publishes the module. `spacetime login`, then `spacetime login show --token` |
| `ANTHROPIC_API_KEY` or `OPENAI_API_KEY` | The model that writes the bots |
| `BUTLER_API_KEY` | An itch.io API key, from itch.io → Settings → API keys |

Repository variables. Only `ITCH_TARGET` is required; the rest show their defaults:

| Variable | |
| --- | --- |
| `ITCH_TARGET` | The itch.io game to upload to, as `user/game` |
| `ITCH_CHANNEL` | `html5`, the itch.io channel the build is pushed to |
| `SPACETIMEDB_URI` | `https://maincloud.spacetimedb.com` |
| `SPACETIMEDB_DB` | `promptnite`. Database names are shared by everyone on the host, so pick another if it is taken |
| `PROMPTNITE_PROVIDER`, `PROMPTNITE_MODEL`, `OPENAI_BASE_URL` | Unset, see the table above |

## Layout

| Path | |
| --- | --- |
| `sim/` | Rules, sandboxed Lua, match simulation |
| `server/` | SpacetimeDB module, and the agent: prompt → Lua (Claude or OpenAI-format APIs) |
| `bindings/` | Generated module bindings (`make bindings`) |
| `client/` | Bevy client, desktop and browser |

The browser client connects to `http://127.0.0.1:3210` / `promptnite` by
default; override with `?uri=…&db=…`. The desktop client reads `PROMPTNITE_URI`
and `PROMPTNITE_DB`.

Created in [T3 Code](https://t3.codes).

### Bot loadouts

Generated bots allocate up to 10 points across `hp`, `speed`, `damage`,
`range`, and `cooldown` (integer 0–5 each):

```lua
build = { hp = 1, speed = 4, damage = 1, range = 3, cooldown = 1 }
```

Build initialization uses a fixed seed so the preview matches combat; tick-time
randomness uses the match seed. Stats are fixed when the script loads. HP is `60 + 20*hp`, speed is
`2.2 + 0.4*speed`, damage is `6 + 2*damage`, reach is `1.2 + 0.15*range`,
and cooldown is `7 - cooldown` ticks. Missing builds retain legacy stats;
invalid declarations are rejected by script validation. Both `state.me` and
enemies expose the resulting stats; `state.rules` reflects the acting bot.
