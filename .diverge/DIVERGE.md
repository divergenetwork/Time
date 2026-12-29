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
on a cron schedule, such as every weekday at nine.

## Setting it up

Make a tool template, and attach it to each agent that should have it, or list it in the `tools` of an agent
template:

```json
{
  "image": {"digest": "sha256:<this image's digest>",
            "references": [{"registry": "registry.diverge.network", "name": "diverge/time"}]},
  "extra_memory": 0,
  "extra_disk": 0,
  "arguments": {},
  "authorizer": "admin"
}
```

- **`arguments`** is empty: it takes none.
- **`authorizer`** must let it message its agent, or no wakeup ever comes: see
  [What it is allowed to do](#what-it-is-allowed-to-do).
- **Each agent has a Time of its own**, with its own wakeups.
- **It keeps running while the agent has it**, so a wakeup comes on time whether the agent is running or
  not.

## What an agent does with it

An agent sees each tool as `time_<name>`.

| tool | what it does |
|---|---|
| `now` | the time now, in UTC, as a Unix time, and in a time zone it names |
| `convert` | says a time in another zone, or when a duration from now is |
| `duration` | the time from one moment to another, in seconds and as an ISO 8601 duration |
| `wakeup` | wakes the agent with a note: once, at an instant to come; or on a cron expression such as `0 9 * * 1-5`, read in a time zone, from an instant on, a number of times or until it is cancelled |
| `list_wakeups` | the agent's wakeups, a page at a time |
| `cancel_wakeup` | cancels a wakeup |

- **A time is written in ISO 8601**: `2026-12-24T09:00:00-06:00`, or without the offset in a time zone it names.
- **Or as a duration from now**, in ISO 8601 or in Prometheus's form: `PT15M` or `15m`, `P2D` or `2d`. Words such as
  `tomorrow 9am` are refused.
- **Time zones are named as the IANA database names them**: `UTC`, `America/Chicago`, `Europe/Paris`.
  Where none is named, it is UTC.
- **A wakeup on a cron fires at most once a minute.** One that would fire more often is refused.
- **An agent has at most 100 wakeups at once.**

## When a wakeup comes

The agent is sent a chat message, which starts it if it is not running. A wakeup that fires once:

```text
<Time>
Wakeup 3: check the deploy
It was set for 2026-12-24T09:00:00-06:00.
</Time>
```

A wakeup on a cron, at each firing:

```text
<Time>
Wakeup 4 (0 9 * * 1-5, America/Chicago): stand-up
This firing is for 2026-12-24T09:00:00-06:00. The next is 2026-12-25T09:00:00-06:00.
</Time>
```

One given a count also says how many more times it fires, and its last says it is the last.

- **A wakeup that came while the tool was stopped comes as it starts**, and says how late it is. One on
  a cron that missed several firings comes once, not once for each.
- **A message that fails to be delivered is sent again every minute** until it is, or the wakeup is
  cancelled.
- **A message your authorizer refuses is not sent again**, and `list_wakeups` says why. A wakeup on a cron still
  comes at its next time.
- **A wakeup without a cron fires once and is gone. One on a cron fires until its count is done, or it
  is cancelled.**

## What it is allowed to do

What its template's `authorizer` allows. It makes one request, and gives a justification with it:

| request | what for |
|---|---|
| `agents/message`, to the agent that has it | the messages above |

`"admin"` allows that, and everything else on your civilization. To allow it only that, name an authorizer tool
of yours that does. With `"none"` it tells the time, and wakes nobody.

## What it keeps

The agent's wakeups, each with its note. They are deleted with the tool or with the agent. Detached from its
agent, the tool stops and keeps them: attached again, it goes on with them, and one that came meanwhile comes
then.

## If it does not work

| what you see | why, and what to do |
|---|---|
| `list_wakeups` says a wakeup was `refused` | the template's `authorizer` does not allow `agents/message`. Make a template with one that does. A wakeup that was to fire once must be set again |
| a wakeup is past its `next`, and has not come | the message is failing. The tool tries each minute, and each try is in its log |

Source: [github.com/divergenetwork/Time](https://github.com/divergenetwork/Time).
