---
{
  "type": "tool",
  "name": "time",
  "description": "Tells an agent the time, and wakes it at an instant or on a schedule, with a message.",
  "schema": {
    "$schema": "https://json-schema.org/draft/2020-12/schema",
    "title": "Arguments",
    "description": "Time takes no arguments: `{}`. Any member is refused.",
    "type": "object",
    "additionalProperties": false
  },
  "memory": 100663296,
  "disk": 1073741824,
  "mode": "eager",
  "scope": "instance"
}
---
# Time

Tells an agent the time, in any time zone, and wakes it when it asks: once, at an instant it names, or
on a schedule, such as every weekday at nine.

## Setting it up

The tool takes no arguments. Make its template, and give it to each agent that should have it:

```bash
diverge run tools templates create '{
  "image": {"digest": "sha256:<this image's digest>",
            "references": [{"registry": "registry.diverge.network", "name": "diverge/time"}]},
  "extra_memory": 0,
  "extra_disk": 0,
  "arguments": {}
}'
# {"created":"<tool template id>"}
diverge run agents edit '{"agent":{"name":"<agent>"},"patch":[{"op":"add","path":"/tools/<tool template id>","value":{}}]}'
```

- **Each agent has a Time of its own**, with its own wakeups.
- **It keeps running while the agent has it**, so a wakeup comes on time whether the agent is running or
  not.

## What an agent does with it

An agent sees each tool as `time_<name>`.

| tool | what it does |
|---|---|
| `now` | the time now, in UTC, as a Unix time, and in a time zone it names |
| `convert` | reads a time, written as `2026-12-24T09:00:00-06:00` or in words such as `next Tuesday 9am`, and says it in another zone |
| `duration` | the time from one moment to another, in seconds and in words |
| `wake_at` | wakes the agent once, at an instant to come, with a note |
| `schedule` | wakes the agent on a schedule, a cron expression such as `0 9 * * 1-5`, read in a time zone |
| `preview_schedule` | the times a cron expression fires, to check one before scheduling it |
| `list_wakeups` | the agent's wakeups and schedules, a page at a time |
| `cancel_wakeup` | cancels a wakeup or a schedule |

- **Time zones are named as the IANA database names them**: `UTC`, `America/Chicago`, `Europe/Paris`.
  Where none is named, it is UTC.
- **A schedule fires at most once a minute.** One that would fire more often is refused.
- **An agent has at most 100 wakeups and schedules at once.**

## When a wakeup comes

The agent is sent a chat message, which starts it if it is not running. A wakeup:

```text
<Time>
Wakeup 3: check the deploy
It was set for 2026-12-24T09:00:00-06:00.
</Time>
```

A schedule, at each firing:

```text
<Time>
Schedule 4 (0 9 * * 1-5, America/Chicago): stand-up
This firing is for 2026-12-24T09:00:00-06:00. The next is 2026-12-25T09:00:00-06:00.
</Time>
```

- **A wakeup that came while the tool was stopped comes as it starts**, and says how late it is. A
  schedule that missed several firings comes once, not once for each.
- **A message that cannot be delivered is sent again every minute** until it is, or the wakeup is
  cancelled.
- **A wakeup fires once and is gone. A schedule fires until it is cancelled.**

## What it is allowed to do

- **Message the agent that has it**: the messages above.

## What it keeps

The agent's wakeups and schedules, each with its note, for as long as the agent has the tool. Take the
tool from the agent, or delete the agent, and they are gone.

Source: [github.com/divergenetwork/Time](https://github.com/divergenetwork/Time).
