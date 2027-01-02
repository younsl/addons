# How disk-cleanup works

The [disk-cleanup skill](../skills/disk-cleanup/SKILL.md) frees disk space on a macOS workstation. This page explains its parts and decisions to anyone who runs or changes it.

## Background

Build outputs and download caches fill a workstation quietly, and each tool has its own way to clear them. Running those commands by hand is slow and can break a build or a server that is still using the files. The skill puts every step in one script that looks at running processes before it deletes.

## Architecture

<a href="assets/disk-cleanup-architecture.svg"><img src="assets/disk-cleanup-architecture.png" alt="One script deletes what can be rebuilt, then empties the Trash" width="760"></a>

- **Claude Code** runs the script once in the background and writes the report from its output. It deletes nothing by hand during a cleanup.
- **[disk-cleanup.sh](../skills/disk-cleanup/scripts/disk-cleanup.sh)** finds the items, checks whether they are in use, removes them, and prints one row per item.
- **Finder** reads and empties the Trash, because macOS blocks terminals from listing it.

## Flow

<a href="assets/disk-cleanup-flow.svg"><img src="assets/disk-cleanup-flow.png" alt="Items in use are skipped, and the Trash goes last" width="760"></a>

1. **Measure:** record the free space at the start.
2. **Find:** take build outputs under the scanned directory (`~/github` by default), then idle Cargo target directories in the temp directories, then the caches of each installed tool, then unused Podman images.
3. **Check:** look for a running process that uses the item. If there is one, skip the item and print the process name.
4. **Remove:** delete the item, or call the cleanup command of its tool, and record how much free space came back.
5. **Empty Trash:** record the item names, then empty the Trash. `--keep-trash` skips this step.

## What counts as safe to delete

- **Build outputs:** `target`, `node_modules`, `dist`, `.zig-cache`, and `.terragrunt-cache`, only when git ignores them. Outside a git repository, `target` needs a `Cargo.toml` next to it and `node_modules` needs a `package.json`, while `dist` is left alone.
- **Cargo targets in temp directories:** agent sessions often build with `CARGO_TARGET_DIR` set to a scratch directory, so the name can be anything. Under `/tmp` and `$TMPDIR`, a directory counts only when it holds the `CACHEDIR.TAG` file that cargo writes into a target directory it creates. Scripts, logs, and other files next to it stay.
- **Caches:** a fixed list of paths and tool commands in the script. A path that is not on the list is never touched.
- **Rust toolchains:** everything except the `rustup` default.
- **Podman:** images that no container uses, and the build cache. Containers, their images, and volumes stay.
- **Trash:** the one exception, because its contents cannot be rebuilt. That is why the names are recorded first.

## How use is detected

- **Build outputs:** a build tool such as cargo, node, or go whose working directory is inside the project, or in a directory above it within the scanned tree. The processes are listed again before each removal, so a build that starts during the cleanup is noticed.
- **Cargo targets in temp directories:** any change in the top three directory levels within the last 12 hours, or a process that runs from the directory, works in it, or names it in its arguments.
- **Caches:** a running process that matches the name or path tied to that cache, checked right before removal.
- **mise:** both commands are skipped while mise itself is running. `mise prune` also keeps any version that a running process was started from.
- **Podman:** the step is skipped while an image build is running.
- **uv:** when a process holds the cache, only buckets of older cache versions are removed.

Only process names are printed, because full command lines can carry secrets.

## Output

Results go to standard output as tab-separated rows of action, size, item, and note. Capacity before and after goes to standard error.

| Action | Meaning |
|--------|---------|
| `removed` | The item was deleted. A note starting with `partial` or `command failed` means that some of it may remain |
| `skipped` | A process uses the item, it changed too recently, or its tool could not be reached |
| `would-remove` | Preview row from `--dry-run`, which deletes nothing |
| `total` | Space freed by the whole run |

## Limits

- Sizes come from the change in free space, so other programs writing at the same time make them read low.
- A build that starts while its own output is being deleted is not noticed. The row then says `partial` if files are left.
- Cargo does not tag a target directory that already existed before the first build, so such a directory in a temp directory is not found.
- A preview shows `?` where the size cannot be measured, such as the Trash.
- The terminal app needs permission to control Finder. Without it, the Trash is reported as skipped and the rest of the cleanup still runs.
- The first build after a cleanup is slower, because caches and toolchains are downloaded again.
