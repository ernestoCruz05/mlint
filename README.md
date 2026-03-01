# mlint

A real-time configuration validator and error banner for MangoWC (Wayland compositor).

mlint watches your MangoWC configuration files for changes, validates them instantly, and displays a helpful error banner when syntax errors are detected. It automatically tracks all included configuration files via `source=` directives.

## Features

- **Multi-file watching**: Automatically discovers and watches all files included via `source=` directives
- **Real-time validation**: Validates configuration immediately when any watched file changes
- **Visual error feedback**: Shows a Wayland banner with detailed error messages
- **Atomic save support**: Works correctly with editors like Vim/Neovim that use atomic saves
- **Zero-config**: Automatically finds your MangoWC config file
- **Low overhead**: Uses inotify for efficient file watching (0% CPU when idle)

## Requirements

- Rust toolchain (1.70+)
- MangoWC compositor
- `mango` binary (for config validation)
- `mmsg` binary (for triggering config reloads)

## Installation

### From Source

```bash
git clone https://github.com/ernestoCruz05/mlint.git
cd mlint
cargo install --path .
```

This installs the `mlint` binary to `~/.cargo/bin/`. Make sure this directory is in your `PATH`.

### Verify Installation

```bash
mlint --help
```

## Usage

### Watch Mode (Primary Use Case)

Watch your MangoWC config for changes and show error banners:

```bash
mlint --watch
```

By default, this watches `~/.config/mango/config.conf` (or `/etc/mango/config.conf` as fallback).

#### Watch a Specific Config File

```bash
mlint --watch ~/.config/mango/config.conf
```

#### Custom Error File Location

```bash
mlint --watch --errors /tmp/mango-err.log
```

### Static Banner Mode

Display a static error banner from a file (useful for testing):

```bash
mlint /path/to/error-file.txt
```

Press Ctrl+C or send SIGTERM to close the banner.

## Running as a Daemon with MangoWC

To automatically start mlint when MangoWC launches, add it to your MangoWC config file:

### Option 1: Using exec-once (Recommended)

Add to your `~/.config/mango/config.conf`:

```
exec-once=mlint --watch
```

This starts mlint automatically when MangoWC starts, and mlint will run in the background watching for config changes.

### Option 2: Manual Daemon Management

If you prefer to manage mlint separately:

```bash
# Start mlint in the background
nohup mlint --watch &> /tmp/mlint.log &

# Check if it's running
pgrep -a mlint

# Stop mlint
pkill mlint
```

## How It Works

### Multi-File Watching

mlint automatically discovers all configuration files referenced by `source=` directives:

1. Parses the main config file for `source=` and `source-optional=` directives
2. Recursively discovers included files (handles nested includes)
3. Watches all discovered files simultaneously
4. Triggers validation when ANY watched file changes

#### Example

If your `config.conf` contains:

```
source=./monitors.conf
source=./keybinds.conf
```

And `monitors.conf` contains:

```
source=./colors.conf
```

mlint will watch all four files:
- `config.conf`
- `monitors.conf`
- `keybinds.conf`
- `colors.conf`

Editing any of these files triggers immediate validation.

### Validation Process

When a watched file changes:

1. mlint runs `mango -p -c <config>` to validate the configuration
2. If valid: hides any existing error banner and triggers config reload via `mmsg -s -d reload_config`
3. If invalid: displays error banner with the exact error message from mango

### Error Banner

The error banner:
- Appears as a Wayland surface on top of other windows
- Shows the complete error message from mango
- Automatically hides when you fix the error
- Survives across workspace/monitor changes

## Supported Source Directive Formats

mlint correctly parses various `source=` directive formats:

```
source=/absolute/path/to/file.conf
source=./relative/path/to/file.conf
source = /path/with/spaces/around/equals.conf
source="/path/with quotes.conf"
source='/path/with single quotes.conf'
source=/path/to/file.conf  # with inline comment
# source=/commented/out.conf
```

Relative paths are resolved relative to the directory containing the config file (not mlint's working directory).

## Troubleshooting

### Error: "failed to watch directory"

This typically means you've hit the inotify watch limit. Increase it:

```bash
# Temporary
sudo sysctl fs.inotify.max_user_watches=524288

# Permanent
echo "fs.inotify.max_user_watches=524288" | sudo tee -a /etc/sysctl.conf
sudo sysctl -p
```

### mlint shows errors but config seems valid

Run `mango -p -c ~/.config/mango/config.conf` manually to see the detailed error output.

### Banner doesn't appear

Check that:
1. MangoWC is running
2. mlint has permission to create Wayland surfaces
3. Run mlint in foreground to see error messages: `mlint --watch`
