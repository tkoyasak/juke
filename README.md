# juke

A Git proxy that lets `jj git push` run your existing `pre-push` hooks.

jj pushes with `git push --no-verify`, which skips the hooks. juke drops that
one option and hands everything else to the real Git unchanged. It has no
dependencies and runs on macOS and Linux.

Hooks share stdout with the push report that jj parses, so juke moves their
output to stderr. Otherwise jj would report a failure for a push that succeeded.

jj also starts Git in your current directory, where Git does not find the hooks
of a relative `core.hooksPath` unless you are at the root of the workspace. juke
starts Git at that root.

## Install

The path of the real Git is fixed at build time:

```sh
REAL_GIT="$(command -v git)" cargo install --locked --git https://github.com/tkoyasak/juke
jj config set --user git.executable-path "$(command -v juke)"
```

Rebuild if that path stops existing. If it leads back to juke, juke reports
the loop and exits.

To stop using it, run `jj config unset --user git.executable-path`.

## Limits

- Hooks run against the working tree, which may differ from the pushed commit.
- In a secondary jj workspace, hooks see that workspace's files but the primary
  workspace's `HEAD` and index. Hooks that compare against them, as pre-commit
  does, may misjudge.
- In a non-colocated repository, Git has no work tree, so hooks that call
  `git rev-parse --show-toplevel` or read `HEAD` fail.
- With `jj -R <path> git push` from outside that workspace, juke does not know its
  root. Git then skips the hooks of a relative `core.hooksPath`.
- When a hook rejects a push, jj may report `Git push output unfamiliar`. The
  push has still been stopped.

## Development

```sh
REAL_GIT="$(command -v git)" cargo test
```

## Credits

The idea and the way arguments are read come from
[yukimemi/hari](https://github.com/yukimemi/hari), which also supports Windows and has an
installer.
