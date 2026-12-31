<img src="docs/brand/mark.svg" width="56" height="56" alt="">

# Ionic

See what you worked on, and what your AI agents did without you.

Ionic runs quietly in the background, reads which app is in front, how long ago you last gave input, and the session logs of Claude Code and Codex. It counts **your time** and shows **agent time** beside it, never added in. Every block can say why it was counted.

![A day in Ionic: your time as solid blocks, agent time as dithered ones](docs/screenshots/day.png)

Install it on macOS or Linux:

```sh
curl -fsSL https://ionic.barnav.pizza/install.sh | sh
```

On Windows, in PowerShell: `irm https://ionic.barnav.pizza/install.ps1 | iex`. If you already have another `ionic` command, such as the Ionic Framework's, this one is installed as `ion`.

```sh
ionic start      # track in the background
ionic            # today
ionic week       # this week against last week
ionic status     # what is tracked, and how to fix what isn't
```

It works without an account. Prompts, replies, code, file names, window titles and keystrokes are never stored.

## Agents on a server

If your agents run on another machine, install `ionic` there, then pair it from your computer:

```sh
ionic remote add my-server
```

This uses your own SSH access. Nothing passes through an Ionic server.

## Build

```sh
cd cli && cargo build --release
cd web && bun install && bun run dev
```

[web/README.md](web/README.md) covers running the server. [docs/mvp.md](docs/mvp.md) is the contract between the parts, and [docs/design-scope.md](docs/design-scope.md) is the longer plan.

## License

[FSL-1.1-ALv2](LICENSE), the Functional Source License that Sentry uses. You can read, run and change Ionic for any purpose except offering a competing product. Each version becomes Apache 2.0 two years after its release.

Version 0.1.0 was released under the AGPLv3 and stays available under it.

Not related to the Ionic Framework.
