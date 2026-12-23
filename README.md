# Time

A tool for [Diverge](https://github.com/divergenetwork/Diverge): an agent
tells the time with it, in any time zone, and is woken by it, once at an
instant or on a cron schedule, with a chat message.

| tool | what it does |
|---|---|
| `now` | the time now, in UTC and in a zone |
| `convert` | reads a time, written exactly or in words, and says it in a zone |
| `duration` | the time between two moments |
| `wake_at` | wakes the agent once, at an instant |
| `schedule` | wakes the agent on a cron schedule, read in a zone |
| `preview_schedule` | the firings of a cron expression |
| `list_wakeups` | the agent's wakeups and schedules |
| `cancel_wakeup` | cancels one |

The [document](Time/.diverge/DIVERGE.md) says how to give an agent the
tool, and the rest.

What follows is for building and releasing the image.

## Building

```sh
cargo check --locked
podman build -f Time/Containerfile .
```

## Releasing

By hand: Actions, `release time`, Run workflow. The image's version is
the `version` of `Time/Cargo.toml`.

## License

[MIT](LICENSE), © Objective Artificial Intelligence, Inc.
