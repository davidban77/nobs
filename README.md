# nobs

A terminal application (a text user interface) for network labs and observability environments. Plain `nobs` opens a screen on the lab it finds from the folder you are in. Every command also works without the screen, so a script can call it. It replaces the labby command line tool and takes in the lab tooling of labcli, the older Python nobs and the network observability lab.

Status: early. Plain `nobs` opens the screen. The devices workbench, the services workbench, the lab workbench, the observability workbench with its alerts view, its logs view and its metrics view, and the chooser work. The lab workbench is for every lab with containerlab nodes. An environment with a `nobs.toml` and no containerlab nodes opens on the devices workbench. The screen can run actions (see [Actions](#actions)). An action that asks a `y/n` question in the table there runs only after you answer `y`. The `nobs docker` group (13 commands), the `nobs containerlab` group (3 commands), the `nobs lab` group (7 commands), the `nobs utils` group (2 commands), the `nobs project` group (2 commands), the `nobs device` group (7 commands), the `nobs sonda` group (10 commands), `nobs tui`, `nobs environment list`, `nobs environment show`, `nobs setup`, `nobs preflight` and the 25 commands that work on an environment (see [The commands of an environment](#the-commands-of-an-environment)) work. The planning papers (requirements, findings, decisions and the plan) are not kept in this repository.

## Releases

A release of nobs holds four files: three archives and one list of checksums. An archive is a `.tar.gz` file, a packed file that holds other files. Each archive holds one file: the program `nobs`. A checksum is a long number computed from a file; when the file changes, the number changes too. GitHub lists each published release at https://github.com/davidban77/nobs/releases.

| File | For |
|---|---|
| `nobs-v<version>-macos-arm64.tar.gz` | a Mac with an Apple chip |
| `nobs-v<version>-linux-x86_64.tar.gz` | Linux on an Intel or AMD processor |
| `nobs-v<version>-linux-aarch64.tar.gz` | Linux on an arm64 processor (arm64 is also called aarch64) |
| `SHA256SUMS` | one checksum for each archive, made with SHA-256, so that you can check that your download is complete and unchanged |

`<version>` is the version of nobs, for example `0.1.0`. The two Linux programs are static: they need no other file to run.

To use nobs, put the archive for your machine and `SHA256SUMS` in one folder. In that folder, check the archive, unpack it and run the program (here on a Mac):

```
$ shasum -a 256 -c SHA256SUMS --ignore-missing
$ tar xzf nobs-v0.1.0-macos-arm64.tar.gz
$ ./nobs --version
```

On Linux, `sha256sum -c SHA256SUMS --ignore-missing` does the same check, and you unpack the Linux archive instead. `--ignore-missing` skips the lines of the archives you did not download. The last command prints `nobs` and the version on one line, for example:

```
nobs 0.1.0
```

If macOS says that it cannot check `nobs` for malicious software, run `xattr -d com.apple.quarantine nobs` once, then run `./nobs` again.

A release is made in three steps. The maintainer is the owner of this repository.

1. After each merge into `main`, GitHub opens or updates one pull request with the title `chore(main): release <version>`. It holds the next version in `Cargo.toml` and `Cargo.lock` and the new part of `CHANGELOG.md`, the list of changes. The tool release-please writes it from the titles of the merged commits: a `fix` raises the last number of the version, a `feat` the middle one. The same run then runs the project's checks and Linux builds on that pull request. The result shows on the pull request as the status "release checks": pending while they run, then success or failure.
2. When "release checks" shows success, the maintainer merges that pull request. GitHub then makes the tag `v<version>` and the release with its notes.
3. In the same run, GitHub checks that the tag matches the version in `Cargo.toml`, builds the three programs, checks the archives, and adds the four files to the release. A tag with another version than `Cargo.toml` stops before anything is built. The files appear on the release some minutes after the release itself.

No access token is stored in the repository for this. All three steps use the token that GitHub gives each run and removes when the run ends. That token cannot start another workflow, so the checks of the release pull request and the build of the release run inside the release-please workflow itself, not in the usual workflows.

The maintainer can still push a tag `v<version>` by hand. Then GitHub checks it, builds the files and puts them on a new draft release, a release that only the maintainer can see until the maintainer publishes it.

A pull request needs a title in the form `type: what changed`, for example `fix: keep the trail on one line`. A check on every pull request says so when the title has another form.

## The screen

Plain `nobs` opens a screen in the terminal. The screen shows the devices of an environment with their health and their alerts, and the services of the lab with their health and their logs. It also shows the test data that Sonda makes (see [Sonda](#sonda)). Every command in the rest of this file does one step without the screen, so a script can call it.

Five words are used in this part:

| Word | Meaning |
|---|---|
| workbench | one view of the screen for one kind of work: `1 devices`, `2 services`, in a lab with containerlab nodes `3 lab`, and last `observability`; the number in front of a name is its key, so observability is `3`, or `4` in a lab with containerlab nodes; the observability workbench has three views of its own, `alerts`, `logs` and `metrics` |
| action | a nobs command that the screen runs for you when you press its key; most actions that can remove data, take services down or change a device ask `y/n` first, and under `write = "ask"` every action that changes something asks (see [Actions](#actions)) |
| stack | one group of containers that Docker Compose starts together: an environment with a `nobs.toml`, one chapter of the book lab, or a labcli lab (see [Where nobs runs from](#where-nobs-runs-from)); the row `sonda only` is listed as a stack too, but it has no containers |
| focus | the part of the screen that gets your keys, the list on the left (the devices or the services) or the tabs, and in the sonda tab also the right panel; in the lab workbench, the chapters, the nodes or the overview; the keys box (`?`), the action menu (`a`), the box of a timeline entry, the box of a question and the box of the flap form while they are open; `→` and `Enter` move it into the selected thing, `←` and `Esc` move it back out (see [Moving around](#moving-around)); the box that has the focus has an accent border and an accent bold title, and no other box has them (see [Colours](#colours)) |
| chooser | the list of environments that `nobs` and `nobs tui` show when no environment holds the current folder, and that `e` opens |

### Starting the screen

Plain `nobs` looks for an environment folder the way every command does: from the folder you are in, upward, or in the folder that `--environment PATH` or the variable `NOBS_ENVIRONMENT` names (see [Where nobs runs from](#where-nobs-runs-from)). When it finds an environment folder, it opens the screen on that environment. When no environment holds the folder, it opens the chooser.

The chooser is a list with one row per environment that `nobs environment list` finds. When you started in a book lab, one row per chapter comes first, and these rows stay in the list. When you open another book lab, its chapters come before all other rows. When you started in another lab without a `nobs.toml`, that lab is the only row. When nobs starts with the chooser, the last row is `sonda only`, also when you open the chooser later with `e`. When nobs started in an environment, the chooser that `e` opens does not have this row. The list stays the one of the folder you started nobs in, also after you open another environment. nobs reads the list again each time it opens an environment.

- An environment row shows the name, the kind `environment`, the folder and the state of its stack (see [The services workbench](#the-services-workbench)). A long folder is cut in the middle, so its end stays visible. When nobs cannot read the `nobs.toml` of a folder, for example because a key is unknown or missing, nobs refuses the environment. Its row has the name of the folder, the reason in place of the path, and the state `refused`. Such a row does not open: the key line offers `Enter why`, and `Enter` shows the file and the reason. The row cuts a reason that does not fit. The text after `Enter` shows up to 200 characters of it.
- The `sonda only` row shows the address of the Sonda server: the `--server` flag of `nobs tui`, else the variable `SONDA_SERVER_URL` in the shell, else the same variable in the `.env` file of the folder you started nobs in, else `http://localhost:8080`. The address is underlined, and in a terminal that supports links it is a link. A login inside the address does not show.
- `j`, `k` and the arrow keys move the selection. `PgUp` and `PgDn` move one page.
- `→`, `l` or `Enter` on an environment that is not refused opens it as if you started nobs in its folder. Every workbench, the three health marks in the header, the error lines, the `.env` file and the actions with their rules are those of that environment (see [The five parts of the screen](#the-five-parts-of-the-screen)). It opens on the workbench that a start in its folder opens, and the time window is 30 minutes again. Nothing of the environment before stays: no filter, no selection, no graph history, no typed login and no action on the run line. nobs sends no new request to the services of the environment before. One exception: when you confirmed the load or the delete of a Sonda scenario just before, nobs still sends it, and does not show the result.
- On the row that is open already, these keys only close the chooser. On another row of the open folder, for example another chapter of the open book lab, they select that row. The lab stays open, and the services workbench shows the services of that row. On a chapter of a book lab that is not open, they open that lab on that chapter.
- The same keys on `sonda only` open the Sonda tab of the services workbench on `sonda only`, with the focus on the tabs. On the screen, `e` opens the chooser again, to change the environment.
- While an action runs or a terminal session is open, nobs asks before it opens another environment, for example `an action is running: stop it and open packt? y/n`. `y` stops the action, closes the terminal sessions, waits for the end of the action and then opens the environment. Any other key keeps them. While nobs waits, `Esc` closes the chooser and keeps the environment before, but the action still stops. When the action does not stop, the environment before stays open and the key line says so. Choose the row again to open the environment without a question.
- When nobs cannot open the environment, the key line says why, for example `packt not opened: <reason>`. The chooser stays open, and so does the environment before.
- While the chooser that nobs starts with is open, nobs asks no service of any environment. It reads only the Docker state of the rows.
- In the chooser that nobs starts with, `q` quits. nobs then exits with 1 and prints one line: `nobs: no environment chosen` when the list has an environment that opens, `nobs: no environment found that nobs can read` when every environment in it is refused, and `nobs: no environment found from here` when it has none.
- `x` closes the red error line when one shows.
- `?` shows these keys. `a` opens an empty action menu, because a row of the chooser has no actions.

The screen needs a terminal. When the input or the output of plain `nobs` is not a terminal, for example `nobs </dev/null` or `nobs | cat`, nobs does not open the screen. It prints the help on stderr and exits with 2, so a script sees text and never a screen.

`nobs tui` opens the same screen on the environment it finds, with `--environment` and `NOBS_ENVIRONMENT` as for plain `nobs`. When no environment holds the folder, it opens the chooser, as plain `nobs` does. `sonda only` reads the `.env` file of the current folder. It has no containers, so its list of services and its overview tab are empty. The flags `--server URL` and `--api-key KEY` set the address and the key of the Sonda tab (see [The Sonda tab](#the-sonda-tab)). `nobs tui` needs a terminal too. When its input or output is not a terminal, it prints `nobs: the screen needs a terminal` and exits with 1.

When nobs cannot read the `nobs.toml` of the folder it starts in, of a folder above it, or of the folder that `--environment` or `NOBS_ENVIRONMENT` names, or when one of these two names a folder that is not an environment, plain `nobs` and `nobs tui` print `nobs: <reason>` as every command does, and exit with 1, before the screen opens.

The screen reads the `.env` file of each stack itself, and asks only the Sonda of the open stack, at the address of that stack. It does not read the `.env` file of a refused environment. A stack has a Sonda address when `--server`, the variable `SONDA_SERVER_URL` in the shell, or that stack's own `.env` file sets it. The stack `sonda only` always has Sonda.

### The five parts of the screen

| Part | Where | What it shows |
|---|---|---|
| header | the first line | the ` nobs ` mark; the environment block, which holds the kind word (`environment` for a folder with a `nobs.toml`, `book lab` or `lab`) and the name of the environment (`name` in `nobs.toml`, else the name of the folder; a book lab always shows the name of the folder); the workbenches as tabs, each with its key: `1 devices`, `2 services`, `3 lab` in a lab with containerlab nodes, and `observability` last, with the open workbench underlined; on the observability tab, `▲` and the number of firing alerts, when at least one alert fires; at the right end, the three health marks and the clock, in UTC (world time, not your local time); in the chooser that nobs starts with, `no environment open` and the clock, or `no environment here` and the clock when the list has no environment; in the chooser that `e` opens, the place you came from and the clock; on the stack `sonda only`, `sonda only` and the server address |
| dim line | the second line | in dim text, the trail, which says where you are, for example `autocon5 › devices › srl1`; then what is behind the open workbench (see below); `? help  q quit` at the right end; in the chooser, `choose an environment, or q to quit`; in the chooser that nobs starts with, `no nobs.toml here can be read: choose a row, or q to quit` when every environment is refused, and `no environment in this folder: choose one, or q to quit` when there is none |
| body | the middle | the open workbench, or the chooser |
| run line | the line above the last | `run  no action has run yet · a actions` before the first action, else the last action and its state, for example `run  lab deploy --sudo-no-prompt -s ch1  exit 0  41s`; `o open` at the right end once there is something to open; when the run pane is open, the pane takes the place of the run line, and `o` moves the focus to it while it is open as a box, and when the open pane has room for only one row, the run line stays and shows `Esc fold` at the right end (see [Actions](#actions)); this hint is hidden while the full text of a timeline row, a question or the flap form is open, because `Esc` closes that first; in the chooser, the run line shows only after an action has run in the open environment, and it has no hint |
| key line | the last line | at most six keys that work now, ending with `a actions  ? help` (see [Moving around](#moving-around)); for a moment after a key that does nothing here, a line that says why; while you type a filter, `filter: <text>  Enter keep  Esc clear`; while a `y/n` question is open, `y yes  Esc no`; while the flap form is open, its keys, for example `Tab next  Enter run  Esc cancel`; the note of an action |

A `y/n` question stands in a box in the middle of the screen, over the open workbench or the chooser, until you answer it. The flap form stands in the same kind of box (see [Actions](#actions)). A flap takes an interface down and up again.

For example, the first two lines of the devices workbench at 100 columns:

```
 nobs   environment autocon5   1 devices   2 services   3 obs ▲1                  m● l● a● 13:42:07
 autocon5 › devices › srl1  ·  Infrahub · 2 devices                                  ? help  q quit
```

The three health marks say whether the screen gets an answer from the metrics service (`m`), the logs service (`l`) and the alerts service (`a`). A good one is only its mark, `●`. Any other one shows its mark and its word: `○?` when the service did not answer, and `○—` when the lab has no such service, its stack is down, or nobs does not know yet whether the stack is up. On a wide screen the labels are whole words, for example `metrics ● logs ○ ? alerts ○ —`. The marks are explained in [Colours](#colours).

The dim line starts with the trail. The trail names the lab, the workbench and the selected thing, with `›` between them, for example `autocon5 › devices › srl1`, or `autocon5 › devices › srl1 › logs` while the logs tab of `srl1` is open. After the trail and `·`, the dim line says what is behind the open workbench. Its pieces stand between `·` marks:

| Workbench | What the dim line says | Example |
|---|---|---|
| devices | the source of truth, which is the system that holds the devices (`Infrahub`, or `file` and the path of the file, or `no file`), with its version when `nobs.toml` names one; the number of devices | `Infrahub 1.11 · 2 devices` |
| services | `services`; how the services run, `compose` or `external`, in the open environment; how many services of the selected stack are up, when it defines some | `services · compose · 7 of 7 up` |
| lab | `topology`; the topology file, from the lab folder | `topology · containerlab/lab.yml` |
| observability | the metrics, the logs and the alerts system, each with its version: the version the system reports, else the version `nobs.toml` names | `Prometheus 3.14 · Loki 3.6 · Alertmanager 0.34` |

When the dim line is too short, whole pieces leave from its end, and `…` stands in their place. When no piece fits, only the trail stays.

The names `Infrahub`, `Prometheus`, `Loki` and `Alertmanager` are underlined when nobs knows the address of the system. In a terminal that supports links, each of them is a link to that address.

nobs asks each of the three systems for its version once, after the system first answers. When nobs was not tested with that version, the run line says so once in a plain sentence, not as an error, for example `run  none  Prometheus 2.40.1 is not a version nobs was tested with (tested: 2.52, 3.14)`. The sentences of all such systems stand side by side, split by `; `. They stay while no action has run; a key does not clear them. nobs is tested with Prometheus 2.52 and 3.14, Loki 3.1 and 3.6, and Alertmanager 0.26 and 0.34. Only the first two numbers of a version count, so `3.14.2` is a tested version.

When the header is too short, it leaves out parts in this order, one step at a time, until it fits:

1. `observability` becomes `obs`.
2. The health labels become one letter: `metrics ●` becomes `m●`.
3. The clock leaves.
4. The kind word leaves; the name stays.
5. The names of the closed workbenches leave; their keys stay.
6. The name is cut and ends in `…`.

The same environment at 60 columns:

```
 nobs   autocon5   1 devices   2   3 ▲1            m● l● a●
 autocon5 › devices › srl1  ·  Infrahub …    ? help  q quit
```

Here the dim line has no room for the number of devices, so `…` stands in its place.

When a data call fails, one red line appears between the dim line and the body (see [Errors](#errors)).

When a list has more rows than its pane can show, the border under the list ends with a mark that counts the hidden rows. `↓16` means 16 rows below the last row shown. `↑3` means 3 rows above the first row shown. `↑3 ↓13` means both. When there is no room for the whole mark, no mark is shown.

The right end of the top border of a box shows its filter, and the time window when it is not 30 minutes. For example, `/BGP 4 of 5  last 15m` means that the filter `BGP` shows 4 of the 5 rows, and that the box shows the last 15 minutes. All boxes share one time window, but only a box that uses it shows it. When there is little room, the count leaves first, then the filter is cut.

### Moving around

One set of keys moves you on every workbench:

| Key | What it does |
|---|---|
| `j` `k` `↓` `↑` | move the selection in the box that has the focus; in the keys box, scroll it |
| `→` `l` `Enter` | go in: open the selected row, for example the tabs of a device, the logs of a service, the details of a Sonda scenario, or the next box of the lab workbench |
| `←` `h` `Esc` | go out: close the box that is open, fold the run pane, or go back to the list |
| `Tab` `Shift-Tab` | open the next or the previous tab of the right side; in the lab workbench, which has no tabs, move the focus to the next or the previous box |
| `[` `]` | where there are tabs, open the previous or the next tab, like `Shift-Tab` and `Tab` |
| `1` `2` `3` `4` | open a workbench |
| `o` | open the run pane and give it the focus; when it is open, give it the focus; when it has the focus, fold it |
| `a` or space | open the action menu of the selected thing |
| `?` | show the keys that work now; a second `?` shows every key |

A row that ends with `›` opens something when you go in on it. On a row without `›`, going in changes nothing. In the lab workbench, the chapter rows have `›` and the node rows do not.

The key line shows at most six keys that work now. The keys that go in, go out and change the tab come first, then the keys of the place. The line ends with `a actions  ? help`, also while the run pane has the focus. While you type in the terminal tab, neither is added, because those keys go to the device. When the line is too short, the keys of the place leave, one whole key at a time, starting from the last one, until the line fits; `a actions  ? help` stay. The devices workbench at 100 columns, then at 60 columns:

```
 Tab next tab  Enter open  j/k move  / filter  a actions  ? help
```

```
 Tab next tab  Enter open  j/k move  a actions  ? help
```

A key that nobs knows but that does nothing in this place says so on the key line, and says where it works, until you press the next key. While the keys box, the action menu or the chooser is open, a key of the screen behind it does nothing, and the key line says so. Some examples:

| Key line | When |
|---|---|
| `nothing to open here` | you go in on a row that opens nothing |
| `[ ] change the tab where there are tabs` | you press `[` or `]` where there are no tabs, for example in the lab workbench |
| `/ filters the devices, the alerts or a log` | you press `/` where there is no list to filter |
| `already at the end of this list or text` | you move past the first or the last row |
| `already at the top` | you go out where there is nothing to go back to |
| `no tabs here` | you press `Tab` where there are no tabs |
| `Esc folds the run pane; then Tab changes the tab` | you press `Tab` while the run pane has the focus, in a workbench with tabs |
| `to use f in this tab, press Enter first` | a device is selected in the device list, and you press a key of the tab on the right side |
| `u works on an environment` | you press the key of an action whose thing is in another place |
| `needs a lab with nodes that nobs reaches over SSH` | the action's thing is here, but the lab does not have what the action needs |
| `u up needs an environment with a nobs.toml` | the stack is not an environment |
| `g fetch: Esc back to the list first` | you press an action key while the run pane has the focus |
| `f logs: nothing to do here` | you choose the dim row of `f` in the action menu while the log has no lines, or in the terminal tab |
| `choose an environment first; a number opens a workbench` | you press a number in the chooser |

`a` or the space bar opens the action menu of the selected thing. It lists every action that works on that thing, one row each: the key, the name, `read` or `write`, and what happens when you choose it, for example `runs at once` or `asks first`. `read` means the action only looks, for example `g fetch`; `write` means it changes something, for example `m maintenance`. A dim row with `cannot run here` is an action that cannot run now. The dim line under it says why, and the next one names the command to type yourself. `j` `k` `↓` `↑` choose a row, `Enter` runs it, and `←` `h` `Esc` close the menu. `Enter` runs the action exactly as its own key does, with the same question. On a dim row, `Enter` runs nothing and the key line shows the reason. A row says what its key does at that moment: the row of `f` says `pause` while the log follows and `follow` while it is paused, and the row of `t` says `connect again` when the terminal session is closed. While the run pane has the focus, no action can run, so every row is dim. While the run pane is open, the menu can cover a part of it. The keys of the actions keep working without the menu. On the observability workbench no action works, and the menu says `no actions here`. In the sonda tab, the menu lists the keys of the tab: `n load scenario` and `d delete scenario` (`write`) and `r refresh` (`read`). When the menu has more rows than its box can show, a bar at its right edge shows where you are. In this example, on the devices workbench at 60 columns, `m` can run and `g` cannot:

```
╭ devices 2 ──────────╮╭ srl1 ─────────────────────────────╮
│   NAME HLTH         ││ Overview   Ifaces  Timeline  Logs │
│▌  srl1 ● degraded  ›││                                   │
│ ●╭ actions ─────────────────────────────────────────────╮│
│  │                                                      ││
│  │ m  maintenance: set on srl1  write · asks first      █│
│  │ g  fetch                     read · cannot run here  ││
├ a│    needs a lab with nodes that nobs reaches over SSH ││
│ ▲│    type nobs device fetch                            ││
│ ▲╰──────────────────────────────────────────────────────╯│
╰─────────────────────╯╰────────────────────────────── ↓5 ─╯
```

The first `?` shows only the keys that work now, in three groups: `move` (the keys that move and go out), `open` (the key that goes in, and what it opens) and `act` (filters, refresh and actions). It has at most 15 lines, and fewer when the screen is too low for its box. The `act` group ends with `a actions`; when the actions do not fit, the last line is `a all actions`. The bottom border names the keys that change the workbench, for example `1 2 3 workbench`. The second `?` shows every key of the workbench, with notes. `?` or `Esc` closes it. The first `?` on the devices list of a book lab:

```
╭ keys  devices workbench ─────────╮
│                                  │
│move                              │
│  Tab next tab                    │
│  j/k move                        │
│open                              │
│  → l Enter open                  │
│act                               │
│  / filter                        │
│  r refresh                       │
│  g fetch                         │
│  s run                           │
│  G check all                     │
│  t terminal                      │
│  a actions                       │
╰─────────────── 1 2 3 4 workbench ╯
```

### The devices workbench

The devices workbench is workbench `1`. It shows the devices of the lab, one row for each, with their health and their alerts, and four tabs for the device you select, six in a book lab and in every lab without a `nobs.toml`. The two more are the Config tab, which keeps the configuration that `g` got, and the Terminal tab. Any other environment with a `nobs.toml` has four tabs, also when it has a topology file, and there the keys `g`, `s`, `G`, `P` and `t` of this workbench do not work. It only reads, except for the actions `m`, `P` and `F`, and for `s` and `t`: `s` runs the command you type on the device, and `t` opens a terminal on it (see [Actions](#actions)). Every lab with containerlab nodes opens on the lab workbench: a book lab, a folder with `nobs_project.yml`, and a lab with a topology file. Without such nodes, an environment with a `nobs.toml` opens on the devices workbench, and so does a labcli lab that has the file `containerlab/lab_vars.yml`. Any other labcli lab, and the row `sonda only` of the chooser, open on the services workbench. These rules are the same for an environment that you open from the chooser. A folder with a `nobs.toml` takes its devices from the system that the `[sot]` block names. Without a `nobs.toml`, a folder with `nobs_project.yml` takes them from that file. A book lab, and a labcli lab that has the file `containerlab/lab_vars.yml`, take them from `lab_vars.yml`. A lab with only a topology file takes them from the topology file. When the devices come from a file, the dim line says `file` and the path of the file.

The data comes from five systems. The first is the source of truth (`sot` for short), which the dim line names. It holds what the lab should look like: its devices, their interfaces, their BGP sessions and the maintenance flag of each device.

| System | What the workbench takes from it | Name on the red error line |
|---|---|---|
| source of truth (here Infrahub, or a file such as `containerlab/lab_vars.yml` in the book lab; see [Where nobs runs from](#where-nobs-runs-from)) | the devices and what they should look like | `sot` |
| Prometheus (stores numbers measured over time) | the live state of the BGP sessions and of the interfaces | `metrics` |
| Alertmanager (holds the alerts) | the alerts | `alerts` |
| Loki (stores log lines) | the log lines of a device, and its RCA records (the root cause analysis that the automation of the environment writes into Loki) | `logs` |
| Prefect (runs the automation flows) | the flow runs, a flow run being one run of a flow | `flows` |

A place whose service the lab does not have shows a dash and a grey sentence, such as `no alerts in this environment`. While the stack that holds the service is down, it says `the environment is down`. In both cases nobs does not ask the service, and no red line shows. The other sentences are `no metrics in this environment` (overview tab), `no logs in this environment` (logs tab), one line for each missing kind in the timeline tab (`no alerts in this environment`, `no logs in this environment`, `no flows in this environment`), `no sot in this environment` (device list), `no sonda in this environment` (Sonda tab) and `no services in this environment` (services workbench, when the environment has no services).

nobs finds each address the way `status` does: the shell variable, then the `.env` file in the folder of the lab, then the default address (see [status](#status)).

At 60 by 15 the workbench looks like this:

```
 nobs   autocon5   1 devices   2   3 ▲1            m● l● a●
 autocon5 › devices › srl1  ·  Infrahub …    ? help  q quit
╭ devices 2 ──────────╮╭ srl1 ─────────────────────────────╮
│   NAME HLTH         ││ Overview   Ifaces  Timeline  Logs │
│▌  srl1 ● degraded  ›││                                   │
│ ● srl2 ● ok        ›││ kind         —    site  lab …     │
│                     ││ maintenance  no   sot   infrahub …│
│                     ││ reach        ssh                  │
│                     ││ Alerts                            │
├ alerts 2 ───────────┤│ ▲ BgpSessionNotUp 10.1.99.2 …     │
│ ▲ srl1  BgpSessio… ›││ BGP sessions   3 intended …       │
│ ▲ srl1  BgpSessio… ›││ ● 10.1.99.2  active  expected est…│
╰─────────────────────╯╰────────────────────────────── ↓5 ─╯
 run  no action has run yet · a actions
 Tab next tab  Enter open  j/k move  a actions  ? help
```

The left side is the list of devices, titled `devices <n>`, with the alerts box under it. `▌` marks the selected device (`>` when nobs uses the ASCII marks, see [Colours](#colours)), and the right side shows that device. A row that ends with `›` opens something when you go in on it (see [Moving around](#moving-around)). These are the columns of the list:

| Column | What it shows |
|---|---|
| `NAME` | the name of the device; `🔧` before it means the device is in maintenance (a yellow `●` when the emoji are off, see [Colours](#colours)); `t` in that place means a terminal session is open |
| `KIND` | `srl` or `ceos`, the kind of the device; another kind is shown as the source of truth gives it, cut to 4 characters (`linux` becomes `lin…`); `—` when the source of truth does not say; it comes from the `kind` key of the device in `lab_vars.yml`, the `kind` attribute of the device in Infrahub, or the node kind of the topology file |
| `HLTH` | the health of the device, from its intended BGP sessions, or from its interfaces in a lab without BGP data, and the live state in Prometheus; see below |
| `SYNC` | whether the device has its intended configuration: `—` before the device was fetched or when it has no intended text; `in sync` in green when it has every intended line; `drift` in yellow when it lacks one or more intended lines; `failed` in red when its last fetch failed |
| `ALRT` | `▲` and how many alerts of the device are firing; empty when none; red when one of them is critical, else yellow; `○ ?` when the alerts service did not answer |

`HLTH` has five values, each after its mark (see [Colours](#colours)). The table is for a lab with BGP data. In a lab without it, the interfaces that the source of truth wants up take the place of the intended BGP sessions, and an interface without a value in Prometheus is not counted:

| Value | Colour | Meaning |
|---|---|---|
| `ok` | green | every intended BGP session is up |
| `degraded` | yellow | an intended session is not up, or Prometheus has no value for it |
| `down` | red | Prometheus has no BGP value for the device; in a lab without BGP data, no value for any interface that should be up |
| `unknown` | dim | the metrics service did not answer |
| `—` | dim | the device has no intended BGP session, so there is nothing to judge; or the lab has no metrics service, or its stack is down |

`KIND` and `SYNC` appear from 100 columns. When a name needs more room, columns leave in this order: `KIND`, `SYNC`, `ALRT`. Then the word under `HLTH` is cut, down to its mark.

The alerts box lists every alert of the lab, newest first. From 100 columns, a row shows the name of the alert, the device and the state (`firing`, `silenced` or `inhibited`), for example `BgpSessionNotUp  srl1  firing`, and the age when there is room. At 60 columns, a row shows the device first and then the name, for example `srl1  BgpSessionNotUp`. A silenced or inhibited alert is dim. The title shows the number of alerts, `?` when the alerts service did not answer, or `—` when the lab has no alerts service or its stack is down. `j` and `k` walk down the list of devices and then into the alerts box. `Enter` on an alert selects its device and opens the timeline tab of that device.

The right side has four tabs, `Overview`, `Interfaces`, `Timeline` and `Logs`. The open tab is a filled block, dark text on the accent colour; without colour it stands between `[` and `]`. The `Interfaces` and `Timeline` tabs show how many rows they hold, for example `Interfaces 4` and `Timeline 11`, when the tab line has room for the numbers. In a book lab and in every lab without a `nobs.toml` it has six, with `Config` between `Interfaces` and `Timeline`, and `Terminal` last. `Enter` on a device moves the focus to the tabs. The tab that is shown stays open.

The Config tab has two views, and `v` switches between them. The intended view opens first. It lists the intended configuration of the selected device: the text that `nobs device render` prints. Within a few seconds, it follows each change of the template and of the source of truth file, such as `containerlab/lab_vars.yml`. Its first line is `intended <time>  <n> lines`, where the time is when the text last changed. Before the first good `g`, the second line says `press g to compare with the device`. After a good `g`, the second line is `fetched <time>  <k> missing`, or `fetched <time>  none missing` when the device has every line. Every intended line that the device does not have is marked `+` in green. nobs reads the intended line and the device's line the way the device reads them: how much space or how many tabs stand between words does not count, and a value in double or single quotes is one word, the same word as without the quotes. So `set / system information location "lab-1"` in the template and `set / system information location lab-1` on the device are the same line. Under a missing line, marked `-` in red, are the device's lines that have the same words except the last one: a hint of what the device has instead. A device line that the intended text also has is never a hint. A line that nobs cannot read this way, for example one with a quote that does not close, is compared as it is written: it gets no hints, and it is never a hint. Only the `+` lines are counted, and a `-` line can be a value that is allowed to be there. `n` and `N` scroll to the next and the previous `+` line. When nobs cannot make the intended text, for example after an error in the template or in the data, the intended view shows `intended: error` and, under it, the error in the words of `nobs device render`. The running view is the configuration that the last good `g` got. Its first line is `fetched <time>  <n> lines`, and before the first good `g` it says `press g to get the running config`. A stopped `g` leaves the tab as it was. A stopped `G` gives the devices that answered before the stop their new text, and leaves the tab of the others as it was. When the last fetch of the device failed, by `g` or by `G`, a line `fetch failed: <the error>` shows in red under the header, and the marks of the last good fetch stay. When the lab has no template for the device's kind, the tab says so, shows only the running view, and has no `v`, `n` or `N`. `j` and `k` scroll both views, and `/` filters their lines.

The terminal tab holds a live shell on the device, the shell of `nobs device shell` (see [Device](#device)). Press `t` on a device, in the list or on any of its tabs: nobs opens the terminal tab, connects if needed, and every key you type goes to the device, `q`, `Esc`, `Tab` and Ctrl-C included. `Ctrl-]` gives the keys back to nobs; the session stays open, and the tab line says `connected`. Then `j` and `k` scroll through the last 2000 lines one row at a time, `PgUp` and `PgDn` one page (the rows of the tab less one), `t` types again at the newest line, and `c` closes the session. While the view is scrolled up, the tab line says how far, for example `3 lines up`. The number always matches the place of the view, also when new output arrives. While the terminal tab is open, the device list steps aside and the terminal uses the whole width. A device with an open session has a `t` beside its name in the list. Up to four sessions stay open; for a fifth, nobs closes the one you typed in longest ago and says so. When the shell ends, the tab says `closed:` and why; `t` connects again. When the login is missing, `t` asks for it on the key line first, as `g` and `s` do. A login you already typed for `g` or `s` is used.

The overview tab shows these lines, from the top:

| Line | Example | What it shows |
|---|---|---|
| identity | `kind —   site lab   role edge` | the kind, the site and the role of the device; `—` when the source of truth does not say |
| source | `maintenance no   sot infrahub   seen 2s ago` | the maintenance flag, the `sot` word, and how long ago the source of truth answered |
| reach | `reach        simulated` | how nobs reaches the devices, from `[devices] reach` of the environment: `simulated` (the simulator plays them) or `ssh` (nobs logs in to them) |
| `Graphs` | `traffic in        800k     ▂▃▄▅▇█▂▃▅▆▇█` | a small graph for each kind of data the device has in the time window: `interfaces up`, `traffic in`, `traffic out` and `BGP sessions up`; each row shows the last value, `—` when there is nothing to count or the metrics have no BGP value for the device, or `?` when nobs has no answer from the metrics service, then the graph, oldest on the left; the section's first line ends with the window, for example `last 30m` (see [Graphs and their history](#graphs-and-their-history)) |
| count | `BGP sessions   3 intended   2 established   1 down` | how many BGP sessions the source of truth intends, how many of them are up, and how many are not up. Sessions whose state nobs did not read are counted apart, as `3 ?` when the metrics service did not answer, or `3 —` when there is no value; a count of zero is then left out, and `down` stands before `established` |
| one per session | `10.1.99.2  ipv4-unicast  active  expected established` | the peer, the address family (the kind of routes the session carries, here IPv4) and the live state |
| alert | `▲ BgpSessionNotUp 10.1.99.2    warning    firing for 21s` | under the heading `Alerts`, the newest firing alert of the device, with its severity as a coloured chip and how long it has been firing; `none` when there is none; `?` when the alerts service did not answer |

When the device has a firing alert, or a session whose live state is a word other than `up`, `?` or `—`, these need attention: the `Alerts` lines and then the BGP session lines move above `Graphs`, and the sessions that are not up come first. On a wide terminal, about 150 columns, the facts (the lines from `kind` to `reach`) stand beside the graphs, and the alerts and the BGP sessions stand below both, at full width.

The live state of a session comes from Prometheus. It is `up`, `down`, `idle`, `connect` or `active`, or `unknown` for any other value. When the environment sets its own `good` value for the BGP metric (see [The map of names](#the-map-of-names)), the state is `up` for that value and `not up` for any other. It is `—` when the metrics service has no value, or when the lab has no metrics service or its stack is down. It is `?` when the metrics service did not answer. The source of truth calls the up state `established`, so `established` and `up` mean the same. When the overview has more lines than its pane can show, its bottom border says how many lines are hidden, for example `↓5`. While the focus is on the tabs, `j` and `k` move the overview by one line.

When the live state is not the intended one, the line ends with `expected <state>`, and the whole line has a red background. This mark is not shown when the state is `?` or `—`, because those say nothing yet.

The interfaces tab shows one row per interface from the source of truth. A row is yellow when its BGP session is not up, or when its admin state is up and its oper state is down. The last line counts the interfaces and the yellow rows, for example `4 interfaces  1 differs`. While the focus is on the tabs, `j` and `k` select the next or the previous row, and `▌` marks the selected row. When the focus leaves the tabs, `▌` is not shown. These are the columns:

| Column | What it shows |
|---|---|
| `INTERFACE` | the name of the interface |
| `INTENT` | the state the source of truth wants for the interface, for example `up` or `down`; `—` when it does not say; from 100 columns |
| `ADMIN` | the admin state from Prometheus, which says whether the interface is switched on in its configuration: `up` or `down`; `unknown` for another value; `—` when Prometheus has no value; `?` when the metrics service did not answer |
| `OPER` | the oper state from Prometheus, which says whether the link really works; the same values as `ADMIN` |
| `PEER` | the peer of the BGP session whose address lies in the subnet of the interface; empty when there is none; from 100 columns |
| `BGP` | the live state of that session, with the same words as the overview tab; empty when there is no session |

The timeline tab merges what happened to the device in a time window, at first the last 30 minutes, newest first: its alerts, its flow runs, its RCA records and its log lines. The first line counts each kind, for example `last 30m   alerts 2  flows 3  rca 1  logs 5`. Each row shows the time in UTC, the kind (`alert`, `flow`, `rca` or `log`) and the first line of the text. `j` and `k` move the row, `Enter` opens its full text in a box, and `Esc` closes the box. Leaving the timeline tab closes it too. In the box, `j` and `k` move the text by one line, and the bottom border says how many lines are hidden. The box keeps the row it opened: newer rows still arrive in the timeline behind the box, and the text in the box does not change. To read another row, press `Esc`, move to it with `j` or `k`, and press `Enter`. `-` halves the window and `+` doubles it, between 1 minute and 24 hours. The same window sets how far back the logs tab looks.

The logs tab shows the Loki lines of the device, newest first, each with its time in UTC, without the RCA records, which the timeline tab shows as `rca`. nobs asks for the last 200 lines at first, then again every 2 seconds while the log follows, and keeps the last 2,000. At the right end of the tab row it shows `<device>  following` or `<device>  paused`. When this does not fit beside all the tabs, as on a screen 60 columns wide, the row of tabs scrolls to make room. When the name still does not fit, the row shows only `following` or `paused`. `f` pauses and resumes, `j` and `k` scroll the log (`j` shows the older lines below, `k` the newer lines above); while it follows, `j` pauses it first, unless the log has only one line, and `k` does nothing, and `/` filters the lines (type the text, then `Enter` keeps the filter and `Esc` clears it). While the log has no lines, the key line does not offer `f pause`, and `f` does nothing. When the log has more lines than the tab can show, the bottom border counts the hidden lines above and below, for example `↑29 ↓3`. A line in JSON shows its `message` field instead of the whole line.

With `backend = "file"` in the `[sot]` block of `nobs.toml`, the devices come from the file of `path`. A lab folder without a `nobs.toml` takes its devices from the file that [Where nobs runs from](#where-nobs-runs-from) names. When it has no such file, the list is empty and shows the grey line `no devices`, and the alerts box is filled when the lab has an alerts service.

The `sot` word of the overview tab is found like this: in a folder with a `nobs.toml`, it is the `backend` key of its `[sot]` block (`infrahub` or `file`); in the book lab and in the other lab folders without a `nobs.toml`, it is `file`, and the devices come from the file that [Where nobs runs from](#where-nobs-runs-from) names, such as `containerlab/lab_vars.yml` in the book lab. In a lab folder with no such file, it is `none`. nobs reads that file again every 10 seconds for the device list and every 5 seconds for the intended view of the Config tab, so an edit shows in the intended view within about 5 seconds and in the device list within about 10.

When nobs cannot open the source of truth, for example because `INFRAHUB_API_TOKEN` is not set or `containerlab/lab_vars.yml` cannot be read, the screen still opens. The red error row under the dim line names it (`sot:` and the reason). The list has no devices. It and the body of the tab show one of these grey lines:

| Grey line | When |
|---|---|
| `no source of truth` | you opened the row `sonda only` of the chooser |
| `source of truth not opened` | opening the source of truth failed |
| `no answer yet` | the source of truth has not answered yet |
| `no devices` | the source of truth answered with no device |

The alerts box is still filled.

### The services workbench

The services workbench is workbench `2`. [The devices workbench](#the-devices-workbench) says which labs open on it. It has two sides.

The services workbench shows one environment at a time. Press `e` (environments) to open the chooser and pick another one. The whole screen then shows that one (see [Starting the screen](#starting-the-screen)). In the chooser, `Esc` goes back to the environment you had.

The left side is the list of the services of the environment. Its title says how many are up, for example `services 21 of 22 up`. `▌` marks the selected service, and `j` and `k` move over the services. The list comes from `docker compose ps --all --format json`, and the defined services from `docker compose config --services`. A cell shows `—` when there is no value, but `ROLE` stays empty for a service whose role nobs does not know. When a name needs more room, columns leave in this order: `ROLE`, `AGE`, `PORT`, `HEALTH`, `STATE`. When `HEALTH` has left, a service whose health is worse than its state shows its health in place of its state, for example `degraded`, `down` or `http 503`. When `STATE` has left too, as at 60 columns with long names, a service that runs and has no bad health shows only its mark and its name. Every other service also shows one word, its health or its state, for example `down`. In this short form, `exited (1)` is written `exit 1`, and `http 503` is written `503`. On a row with a word, a long name is cut in the middle to make room for the word, for example `infr…ache` for `infrahub-cache`. On another row, a name is cut only when it is longer than the list is wide.

| Column | What it shows |
|---|---|
| `SERVICE` | the name of the service, after its mark |
| `STATE` | `running`, `exited (<code>)` and so on, as Docker reports it |
| `HEALTH` | the Docker health check when the container has one, else the HTTP check (see below) |
| `PORT` | the first published port |
| `AGE` | how long the container has run |
| `ROLE` | the part the service plays in the environment, for example `metrics`, `logs`, `alerts`, `sot` or `simulator` |

The right side shows the selected service, with tabs. The open tab is a filled block, as in the devices workbench. A tab that a service cannot have is not drawn.

- `overview`: the image and its version, the state and since when, the health, the ports with the address to open, the role, the services it depends on, and the last lines of its log. From about 173 columns, these log lines stand beside the other facts, not below them. When the rows do not fit, the blank rows leave first, then the oldest log lines, so the newest log line stays. When the pane is too low even for that, as at 60 by 15, its bottom border says how many rows are hidden, for example `↓2`.
- `logs`: the log of the service (see below).
- `terminal`: a shell inside the service, after you press `t` (see below).
- `scenarios`: only on the simulator, the scenarios of Sonda (see [The Sonda tab](#the-sonda-tab)).

In a terminal that supports links, each address in the overview is a link: click it to open the service. The output of `nobs status` and the addresses that `nobs up` prints are links in the same way.

These keys act on the selected service. They are also rows of the action menu (`a`), which say what the key does at that moment, for example `logs: pause the logs of grafana`:

| Key | What it does |
|---|---|
| `b` | restart the service: asks `y/n`, then runs `nobs restart <service>` |
| `f` | open the logs tab and follow the log |
| `t` | open a shell in the service, in the terminal tab: runs `nobs exec <service> sh` |

For a chapter of a book lab, `b` and `t` run `nobs docker restart -s <chapter> <service>` and `nobs docker exec -s <chapter> <service> sh`. Opening a shell is a write action: when the environment's `nobs.toml` sets `write = "deny"` under `[actions]`, `t` shows `needs an environment that allows writes; its nobs.toml sets [actions] write = "deny"` and opens nothing. On a labcli lab, on `sonda only` and on an external host, `b` and `t` are not offered. In the terminal tab, `Ctrl-]` leaves the shell and keeps it open, `t` types in it again and `c` closes it.

The environment actions `u`, `d`, `X`, `R`, `p` and `s` act on every service. They work from any service row, and from the title row of the list: press `k` on the first service to select the title row. Their menu rows say so, for example `up: start every service of autocon5`. The `y/n` questions of `u`, `d` and `X` say so too, for example `Stop every service of autocon5? y/n`. `b` works on a service row only.

The HTTP check is the probe of `nobs status`. It sends one HTTP GET request to each of the seven services that command asks (see [status](#status)), and it finds each address in the same way: the shell variable, then the `.env` file of the stack, then the default address. For Sonda, `--server` comes first, then the shell variable, then the `.env` file of the stack, then the default address. It checks a service only while the lab has it and its stack is up. The seven services have these names in the compose file: `grafana`, `prometheus`, `loki`, `alertmanager`, `infrahub-server`, `prefect-server` and `sonda-server`. Every other service shows `—` under `HEALTH`. `ok` means the service answered with a status code below 400, `http <code>` means 400 or more, and `down` means no answer.

A state is shown after its mark and in colour (see [Colours](#colours)): green for `running` and `ok`; yellow for `paused`, `restarting` and every `http <code>`; red for `down`, `exited` and `dead`; dim for `created`. `AGE` is dim.

The logs tab shows the log of one service. Press `→`, `l` or `Enter` on a service in the overview tab to open it. nobs asks Docker Compose for the end of the log, then for the new lines. At the right end of the tab row, nobs shows `<service>  following` while the log follows new lines, and `<service>  paused` after you press `f`. When this does not fit beside all the tabs, the row of tabs scrolls to make room. When the name still does not fit, nobs shows only `following` or `paused`. `f` pauses and resumes. While the log has no lines, the key line does not offer `f pause`, and `f` does nothing. `k` scrolls back and `j` forward; while the log follows, `k` pauses it first, unless the log has only one line, and `j` does nothing. When the log has more lines than the tab can show, the bottom border counts the hidden lines above and below, for example `↑29 ↓3`. `/` filters the lines: type the text, then press `Enter` to keep the filter or `Esc` to clear it (to clear a kept filter, press `/` and then `Esc`). `Esc` closes the logs and returns to the list.

### How often the screen asks

| What | How often |
|---|---|
| the state of each stack and the services of the selected stack (`docker compose config --services` and `docker compose ps`, in the same pass) | every 2 seconds, for every stack; never for a refused environment |
| `HEALTH` (the HTTP check) | every 5 seconds, for the selected stack of the open environment |
| the logs | the last 200 lines at first, then new lines every 2 seconds; the last 2,000 lines are kept |
| the Sonda tab | every second |
| the devices (the source of truth) | every 10 seconds |
| the BGP sessions and the interfaces (Prometheus) | every 2 seconds |
| the alerts (Alertmanager) | every 2 seconds |
| the log lines of the selected device (Loki) | every 2 seconds, while the timeline tab is open, or while the logs tab is open and follows |
| the log lines of every device (Loki) | every 2 seconds, while the logs view of the observability workbench is open and follows |
| the RCA records of the selected device (Loki) | every 2 seconds, while the timeline tab is open |
| the flow runs (Prefect) | every 5 seconds, while the timeline tab is open |
| the nodes of a book lab (`docker ps -a`) | every 5 seconds |

The screen asks a service only while the lab has it and the stack that holds it is up (see [The devices workbench](#the-devices-workbench)).

### The Sonda tab

The sonda tab shows the scenarios of a running `sonda-server` (see [Sonda](#sonda)). It keeps asking the server for the list. It never waits for the server, so a key works at once even when the server does not answer. The tab has four parts:

| Part | What it shows |
|---|---|
| top line | the server address, without the login when it holds one; `refreshed <n>s ago`, the age of the last good answer, or `no answer yet`; the last error and its age, `(<n>s ago)`, when there is one. When the line is too short, whole parts leave: first `refreshed <n>s ago` or `no answer yet`, then the server address. An error that is still too long keeps its end and its age, for example `… refused (os error 61) (2s ago)`. With no error, a server address longer than the line leaves too, and only `…` shows |
| left table | the scenarios, with the columns `ID` (its first 8 characters), `NAME`, `STATE`, `ELAPSED` (the time since the scenario started, such as `12s`, `1m 37s` or `1h 2m`) and `DEGRADED`; `▌` marks the selected scenario |
| right panel | the details of the selected scenario (`details` in the keys of `?`): first one line in words of what it plays, for example `plays srl1 ethernet-1/1: the usual values for 30s, then srl_interface_oper_state 2 for 10s`, or `plays a scenario nobs cannot read` for a shape nobs does not know; then what `nobs sonda stats` prints for it, as `field  value` lines sorted by name (a text value keeps its quotes, for example `state  "running"`), then what `nobs sonda show` prints for it; a line wider than the panel goes on in the next line, and a word wider than the panel goes on in pieces, so no letter is lost; when the panel has more lines than its room, its bottom border says how many lines are hidden, for example `↓2` |
| bottom line | the keys of the tab, empty while the focus is on the services list, and without `j/k select` while the focus is on the right panel; or `load: <path>` while you type a path; or, for three seconds, the answer to a load or a delete |

A state is shown as the server sends it, for example `running`, `paused` or `finished`. When the table is too narrow for all columns, whole columns leave in this order: `ID`, then `DEGRADED`, then `ELAPSED`, then `STATE`. `STATE` leaves only when the longest name does not fit beside it. `NAME` never leaves, and its column is at least as wide as its title; a name too long for the table ends in `…`. For example, inside a stack the table shows `NAME`, `STATE` and `ELAPSED` at 100 columns; at 60 columns it shows `NAME` and `STATE` for short names such as `cpu`, and only `NAME` for a name such as `interface-flapping`.

`→`, `l` or `Enter` on a scenario moves the focus from the tabs to the right panel. `←`, `h` or `Esc` moves it back: from the right panel to the tabs, then to the services list. With the focus on the right panel, `j`, `k` and the arrow keys move the text of the panel by one line, and do not select another scenario. These keys work when the focus is on the tabs or on the right panel:

| Key | What it does |
|---|---|
| `j` or down arrow | with the focus on the tabs, select the next scenario |
| `k` or up arrow | with the focus on the tabs, select the previous scenario |
| `r` | ask the server for the list now |
| `n` | ask for the path of a scenario file: type it, then press `Enter` to load it or `Esc` to cancel; `Backspace` removes the last character; when the rule of `nobs.toml` asks first (see [The rule](#the-rule)), `Enter` asks `load <path> into the simulator at <address>? y/n`, without the login of the address: `y` loads it, any other key cancels |
| `d` | ask `delete <name>? y/n` about the selected scenario: `y` deletes it, any other key cancels |

The key line, the first `?` (in the group `act`) and the action menu name `n`, `d` and `r`. `Enter` on a row of the menu does what the key does. With the focus on the tabs, at 60 columns:

```
 Enter details  Tab next tab  n load  a actions  ? help
```

While a question is open (the path after `n`, the load question, or the delete question after `d`), the keys answer the question: `Esc` closes it, and `q` does not close the screen (in the path, `q` is typed like any other letter; in the load and delete questions, any key but `y` cancels). The load and delete questions stand in the box of a question, without a command (see [Actions](#actions)). While you type the path and the run pane is open, the first `Esc` folds the pane. Outside a question, `q` closes the screen and `Esc` goes out, as above.

The address of the server comes from `--server URL`, then the variable `SONDA_SERVER_URL` in the shell, then the same variable in the `.env` file of the stack, then a default address: `http://localhost:8085` for a stack of a lab or environment, and `http://localhost:8080` for `sonda only`. The key comes from `--api-key KEY`, then the variable `SONDA_API_KEY` in the shell, then the same variable in the `.env` file of the stack. An empty value counts as not set. The flags work on `nobs tui`; plain `nobs` has no flags for them.

When the server stops answering, or no reply comes within 10 seconds, the tab keeps the last good list and stats. The top line then shows how old they are, the error and how old the error is.

`n` sends a file only when `nobs sonda load` would send it. A pack, or any other file that is not `runnable`, is refused, and the bottom line shows `nobs: <path>: <reason>`. A path that does not start with `/` is read from the folder where you started nobs.

### The lab workbench

The lab workbench is workbench `3`. It exists in every lab with containerlab nodes: a book lab (see [Book lab](#book-lab)), a folder with `nobs_project.yml` (see [Project](#project)), and a lab with a topology file, also one with only a topology or one with a `nobs.toml` (see [Where nobs runs from](#where-nobs-runs-from)). Such a lab opens on it. In a lab without containerlab nodes, for example an environment with a `nobs.toml` and no topology file, or a lab with only a compose file, the header shows the tabs `1 devices`, `2 services` and `3 observability`.

In a book lab, at 60 by 15, it looks like this:

```
 nobs   book-lab   1   2   3 lab   4            m○— l○— a○—
 book-lab › lab › ch1  ·  topology …         ? help  q quit
╭ nodes 2 ────────────╮╭ ch1 ──────────────────────────────╮
│ NAME        STATE   ││ Overview                          │
│ nobs-t-srl1 ● runni…││                                   │
│ nobs-t-srl2 ○ absent││ Chapter                           │
│                     ││ topology  containerlab/lab.yml    │
│                     ││ project   netobs                  │
╰─────────────────────╯│ Nodes   1 of 2 running            │
╭ chapters 2 ─────────╮│ ● nobs-t-srl1  nokia_srlinux  run…│
│▌ ch1  ● up 1/1     ›││ ○ nobs-t-srl2  nokia_srlinux  abs…│
│  ch2  ● down 0/1   ›││ Services   1 of 1 running         │
╰─────────────────────╯╰────────────────────────────── ↓1 ─╯
 run  lab deploy --sudo-no-prompt …  exit 0  41s     o open
 Tab focus  j/k move  D deploy  X destroy  a actions  ? help
```

The left side has two boxes. The `nodes` box lists the nodes of the topology file (the containerlab file that names the network devices of the lab), with the columns `NAME`, `KIND` and `STATE`. `KIND` appears from 100 columns, when the names leave room for it. When a name needs more room, the word under `STATE` is cut, down to its mark. The state comes from `docker ps -a`, which the screen runs as you, without `sudo`:

| State | Mark and colour | Meaning |
|---|---|---|
| `running` | `●`, green | the container of the node runs |
| another Docker state, for example `exited` | the mark and colour of that word (see [Colours](#colours)), for example `●` in red for `exited` | the container exists but does not run |
| `absent` | `○`, dim | the node has no container |
| `?` | `○`, dim | the last call failed, or no answer came yet |

Under it, the `chapters` box lists the chapters of the lab, each with its state, as in the services workbench (see [The services workbench](#the-services-workbench)). A chapter counts only its own services. The workbench opens with the focus on the chapters. With the focus on the chapters, `j` and `k` move the selected chapter, which `▌` marks. `→`, `l`, `Enter` or `Tab` moves the focus to the nodes. With the focus on the nodes, `j` and `k` move the selected node, and `▌` marks it only then. The chapter keeps its `▌`, and the action keys act on the selected chapter. A node row opens nothing, so going in on it says `nothing to open here`. The next `Tab` moves the focus to the overview on the right side, which then has the accent border (see [Colours](#colours)). With the focus on the overview, `j` and `k` move its text by one line, and the action keys still act on the selected chapter. When the overview has more lines than its pane can show, its bottom border says how many lines are hidden, for example `↓1`. The next `Tab` moves the focus back to the chapters. `Shift-Tab` goes the other way. `←`, `h` or `Esc` moves the focus back one box.

The right side shows the selected chapter on one tab, `Overview`. It has four parts, each with a bold heading:

| Part | What it shows |
|---|---|
| `Chapter` | two lines: `topology`, the topology file, from the lab folder; and `project`, the Docker Compose project of the lab (see [Flags and variables](#flags-and-variables)) |
| `Nodes` | how many nodes run, for example `1 of 2 running`, or `?` when the last `docker ps -a` failed; then one line for each node, with its name, its kind and its state |
| `Services` | how many of the services the chapter defines have a running container, for example `0 of 1 running` for a chapter that defines one service and has no container; `?` when not known yet, or when a call failed |
| `Last run` | the last action on this chapter and how it ended, for example `lab deploy --sudo-no-prompt -s ch1   exit 0`; `none` when there was none |

At 60 and at 100 columns the key line is `Tab focus  j/k move  D deploy  X destroy  a actions  ? help`. The other actions are in the action menu (`a`) and in the help (`?`). `D`, `X`, `P`, `R`, `U`, `B` and `S` are actions (see [Actions](#actions)).

The lab runs one chapter at a time. So `D`, `U`, `B` and `X` take the services of the other chapters down. `R` and `P` take every chapter down. Their questions say "scenario". In the book lab, a scenario is a chapter: the folder under `chapters/` that holds its compose file (see [Book lab](#book-lab)). It is not a Sonda scenario.

`D`, `X`, `P`, `R` and `S` always add `--sudo-no-prompt` (see [Flags and variables](#flags-and-variables)). When `LAB_SUDO` is on, they run `sudo containerlab`. `U` and `B` do not run containerlab, so they never run `sudo`.

When `sudo` needs a password, the screen steps aside after the `y/n` question (`S` has no question) and `sudo` asks on your terminal. For `X` you see:

```
nobs: lab destroy runs containerlab with sudo;
      sudo asks for your password, nobs never sees it
Password:
```

The last line is the prompt of `sudo` itself. This is the Mac prompt; on Linux it is `[sudo] password for <user>:`.

nobs never sees your password. After a good password the screen comes back and the action runs. By default, `sudo` remembers the password in this terminal for a few minutes, so the next action usually does not ask.

When `sudo` gets no good password (three wrong tries, or `Ctrl-C` or `Ctrl-\` at its prompt), the screen comes back and nothing runs. The run pane says `not run` with the line `nobs: lab destroy: sudo got no password; nothing ran`, and the chapter row gets no `!`. When `sudo` cannot run at all, the line is `nobs: lab <command>: cannot run sudo: <error>; nothing ran`. Press the key again to try again. The lines on your terminal stay there and show again after you quit.

If `sudo` is set never to remember a password, the action still cannot run. It ends with `exit 1` and gets the `!` mark like any action that fails (see [Actions](#actions)), and the run pane shows the line `nobs: lab <command>: sudo needs a password and cannot ask for it here; run sudo -v in this terminal, then try again`. The screen does not step aside a second time.

When you type a `nobs lab` command with `--sudo-no-prompt` yourself and `sudo` needs a password, nobs fails at once with `exit 1`:

```
sudo: a password is required
nobs: lab destroy: sudo needs a password and cannot ask for it here; run sudo -v in this terminal, then try again
```

Run `sudo -v`, then the command again.

#### A project folder or a hand-written topology

A folder with `nobs_project.yml`, or a lab with a topology file you wrote yourself, has no chapters. Its lab workbench has the `nodes` box on the left and the overview on the right, and it opens with the focus on the nodes. `Tab` and `Shift-Tab` move the focus between the nodes and the overview. The title of the overview is the name of the lab folder. A project folder before the first render, at 60 by 15:

```
 nobs   project-two-node   1   2   3 lab   4    m○— l○— a○—
 project-two-node › lab  ·  topology …       ? help  q quit
╭ nodes 0 ────────────╮╭ project-two-node ─────────────────╮
│  NAME  STATE        ││ Overview                          │
│                     ││                                   │
│                     ││ Lab                               │
│                     ││ topology  containerlab/lab.clab.y…│
│                     ││ files     not rendered            │
│                     ││                                   │
│                     ││ Nodes   0 of 0 running            │
│                     ││                                   │
│                     ││ Last run   none                   │
╰─────────────────────╯╰───────────────────────────────────╯
 run  no action has run yet · a actions
 Tab focus  D deploy  X destroy  R render  a actions  ? help
```

The overview has three parts, `Lab`, `Nodes` and `Last run`. The first three lines of this table stand under `Lab`:

| Line | What it shows |
|---|---|
| `topology` | the topology file; in a folder with `nobs_project.yml` it is `containerlab/lab.clab.yml`, the file `nobs project render` writes |
| `project` | the Docker Compose project, only when the lab has a project name (the `project` key of the `[services]` block of its `nobs.toml`) |
| `files` | only in a folder with `nobs_project.yml`: whether the files under `containerlab/` are what `nobs project render` would write now |
| `Nodes` | how many nodes run, then one line for each node; `0 of 0 running` while the topology file is not written yet |
| `Last run` | the last action of the workbench and how it ended; `none` when there was none |

The `files` line counts the same files that `nobs project render --check` names (see [Project](#project)). The screen checks again every 5 seconds, after `r` and after each action. The check writes nothing.

| `files` says | Meaning |
|---|---|
| `not rendered` | none of the files that render writes exists |
| `as rendered` | every file is what render would write, so `render --check` would write nothing |
| `1 of 4 differ` | 1 of the 4 files is missing or is not what render would write |
| `error: <text>` | the project file or a template has an error; a long text is cut at the border |
| `?` | no answer yet, in the first seconds |

| Key | What it does | In a folder with `nobs_project.yml` | In a lab with a topology file and no `nobs_project.yml` |
|---|---|---|---|
| `D` | deploy the nodes | `nobs --environment <lab folder> project deploy --sudo-no-prompt`, which writes the files first | `nobs --environment <lab folder> containerlab deploy --sudo-no-prompt` |
| `X` | destroy the nodes | `nobs --environment <lab folder> containerlab destroy --sudo-no-prompt` | the same |
| `R` | write the files only | `nobs --environment <lab folder> project render` | nothing; the key line and `?` do not name it |
| `S` | show the nodes | `nobs --environment <lab folder> containerlab inspect --sudo-no-prompt` | the same |

`D` and `X` ask `y/n` first. `R` and `S` run at once (see [Actions](#actions)). `D`, `X` and `S` act on the same topology file, the one the `topology` line names. The keys act on the nodes only. The services of the lab's compose file stay in the services workbench. When `sudo` needs a password, the screen steps aside as described above, and its lines name the whole command, for example `nobs: containerlab destroy runs containerlab with sudo;`.

### The observability workbench

The observability workbench has three views. The alerts view shows every alert of the lab in one table, the newest first. The logs view shows the log lines of every device of the lab in one stream, the newest first. The metrics view shows one row for each device of the lab, with how many of its interfaces and of its BGP sessions are up. It is workbench `3`, or `4` in a lab with containerlab nodes, which has the lab workbench as `3`. Every lab has it. `Tab` and `]` open the next view, `Shift-Tab` and `[` the previous one. The first time you open the workbench, it shows the alerts view. After that, it opens on the view you left it on. A visit to the workbench does not change the open tab of the other workbenches: when you press `1`, the device is still on the tab it had before. The alerts view shows the alerts that the screen already asks for the devices workbench, in the same order as the alerts box, and it sends no request of its own.

Above the views, four panels sum up the environment: `alerts`, `silences`, `metrics` and `logs`. A silence is a rule in Alertmanager that mutes matching alerts for a time. Each panel shows a number, for example `2 firing  1 silenced` or `0 active`, and under it a small graph of that number over the time window (see [Graphs and their history](#graphs-and-their-history)). The `firing` number counts every firing alert, silenced and inhibited ones included, the same alerts as its graph; `silenced` says how many of them are silenced. Before there is any history, a panel says `no data yet`. On a small screen, the four panels fold into one line, for example `alerts 2 firing · silences 0 · metrics — · logs —`.

The logs view shows the Loki lines that name a device, without the RCA records. Each row shows the time in UTC, the name of the device and the text. nobs asks for the last 200 lines every 2 seconds, only while the logs view is open and follows, and keeps the last 2,000 lines. It uses the time window of the timeline tab (see `-` `+` in [Keys](#keys)). The first row says `all devices` and how many lines the view shows, for example `all devices   6 lines`, and at its right end `following` or `paused`. With a filter, the count moves from the first row to the top border, for example `/BGP 3 of 6`: the filter shows 3 of the 6 lines. `following` or `paused` stays in the first row. The word `following` or `paused` also shows while the view has no lines. `f` pauses the view and resumes it. While the view has no lines, the key line does not offer `f pause`, and `f` does nothing. While the view is paused, `>` marks one line, at first the newest. `j` and `k` move the mark, and `Enter` opens the device of the marked line in the devices workbench, on its logs tab. On a line of a device that is not in the lab, the key line does not offer `Enter`, and it does nothing. `/` filters the lines: type the text, then `Enter` keeps the filter and `Esc` clears it. When the lab has no logs service, the view shows the grey sentence `no logs in this environment`, then `to add them, write the address in the environment's .env:` and `  LOGS_URL=http://localhost:3001`. When the stack is down, it shows `the environment is down`. When the logs service does not answer, the view shows only `following` or `paused`, and the red line `logs: <error>  <n>s ago` shows above the pane.

The metrics view reads the values that the screen already asks for the devices workbench and the history of the graphs, and it sends no request of its own. It has one row for each device, in the order of the devices list. `INTERFACES UP` takes the interfaces that the source of truth wants up and shows a bar and how many of them are up, for example `████░░░░░ 1/2`; an interface that the metrics service does not report, such as a loopback, is not counted. `BGP SESSIONS UP` shows a bar and how many intended sessions are established, as the overview tab of the device counts them, for example `2/3`. This column shows only when the metrics have BGP data (see [What nobs finds in the metrics](#what-nobs-finds-in-the-metrics)). `TRAFFIC IN` shows a small graph of the traffic into the device over the time window, and its title names the window, for example `TRAFFIC IN, LAST 30m`, or `TRAFFIC IN 30m` when the column is narrow. A dash means there is nothing to count or draw, or that the metrics have no BGP value for the device. Under the rows, a larger chart shows the marked device over the time window, titled `srl1 · traffic in, bit/s   last 30 minutes` when the device has traffic data in the window, else `srl1 · interfaces up   last 30 minutes`. When nobs does not know yet whether the stack is up, `INTERFACES UP` shows `?` and `TRAFFIC IN` shows a dash. A bar is yellow when fewer are up than wanted, else green. When the metrics service answers but has no value for a device, its row says `no data`, in grey. `▌` marks one device, at first the first row; `j` and `k` move the mark, `/` filters the devices by name, and `Enter` opens the marked device in the devices workbench, on its interfaces tab. When the lab has no metrics service, the view shows the grey sentence `no metrics in this environment`, then `to add them, write the address in the environment's .env:` and `  METRICS_URL=http://localhost:9090`. When the stack is down, it shows `the environment is down`. Before the first answer, the cells show `?`. When the metrics service does not answer, the cells show `?`, and the red line `metrics: <error>  <n>s ago` shows above the pane. When the lab has no device list, the view shows the same grey note as the devices list.

At 60 by 15 it looks like this:

```
 nobs   autocon5   1   2   3 obs ▲1                m● l● a●
 autocon5 › observability › alerts           ? help  q quit
 alerts 2 firing · silences 0 · metrics — · logs —
╭  Alerts  2  Logs  Metrics ───────────────────────────────╮
│ NAME                      DEVICE SEVERITY  STATE         │
│▌BgpSessionNotUp 10.1.99.2 srl1    warning   firing      ›│
│ BgpSessionNotUp 10.1.2.2  srl1    warning   silenced    ›│
│                                                          │
│                                                          │
├ BgpSessionNotUp  srl1 ───────────────────────────────────┤
│summary   peer 10.1.99.2 is active, expected established  │
│started   13:41:46                                        │
╰ metrics ● ok  logs ● ok  alerts ● ok ────────────────────╯
 run  no action has run yet · a actions
 Tab next view  [ ] view  a actions  ? help
```

The top border names the three views, `Alerts`, `Logs` and `Metrics`, with the open view as a filled block; after `Alerts` it says how many alerts the table shows, for example `Alerts 2  Logs  Metrics`. The bottom border says where the metrics, the logs and the alerts stand, for example `metrics ● ok  logs ● ok  alerts ● ok`; each is `● ok`, `—` or `○ ?`. The alerts table has five columns. When a name needs more room, the others leave in this order: `SINCE`, `SEVERITY`, `STATE`, `DEVICE`.

| Column | What it shows |
|---|---|
| `NAME` | the name of the alert |
| `DEVICE` | the device the alert names; `—` when it names none |
| `SEVERITY` | the severity of the alert; `—` when it has none |
| `STATE` | `firing`, `silenced` or `inhibited`; a silenced or inhibited row is grey, as in the alerts box |
| `SINCE` | how long ago the alert started |

`▌` marks the selected alert. The lower box shows it. Its top line names the alert and its device. Under it come the `summary` text of the alert, else its `description`, then the line `started` with the time, and, when there is room, the line `severity`. The first time you open the workbench, the newest alert is selected. From then on, when a new list of alerts comes, the selection stays on the same alert while it exists, also when you leave the workbench and come back.

The view follows the state of the alerts service:

| State | Top | Inside |
|---|---|---|
| the lab has no alerts service | `Alerts —` | the grey sentence `no alerts in this environment`, then `to add them, write the address in the environment's .env:` and `  ALERTS_URL=http://localhost:9093` |
| the stack is down | `Alerts —` | the grey sentence `the environment is down` |
| nobs does not know yet whether the stack is up | `Alerts —` | nothing |
| the service runs, but no list has come yet or since `x` closed its error | `Alerts ?` | the last list of alerts, or nothing before the first one |
| the service answers with no alert | `Alerts 0` | a grey `none` |
| the service does not answer | `Alerts ?` | nothing; the red line `alerts: <error>  <n>s ago` shows above the pane (see [Errors](#errors)) |

When the table is not shown, the key line at 60 columns is `Tab next view  [ ] view  - + time window  a actions  ? help`.

| Key | What it does |
|---|---|
| `j` `k` and the arrow keys | in the alerts view, move the selection, and the lower box follows; in the logs view, move the mark; while the view follows, `j` pauses it first, unless the log has only one line; in the metrics view, move the mark |
| `Tab` `Shift-Tab`, `]` `[` | open the next or the previous view, `alerts`, `logs` or `metrics` |
| `f` | in the logs view, pause the view or follow it again |
| `/` | in the alerts view, filter the alerts by name, device, severity or state; in the logs view, filter the lines; in the metrics view, filter the devices by name; while you type, `Enter` keeps the filter and `Esc` clears it |
| `→` `l` `Enter` | in the alerts view, on an alert that names a device of the lab, open that device in the devices workbench, on its timeline tab; in the paused logs view, on a line of a device of the lab, open that device in the devices workbench, on its logs tab; in the metrics view, open the marked device in the devices workbench, on its interfaces tab; on any other alert or line the key line does not offer it, and it says `nothing to open here` |
| `r` | ask for new data now |
| `-` `+` | halve or double the time window of the graphs, between 1 minute and 24 hours |

### Graphs and their history

The graphs of the observability workbench and of the device overview draw a history: the recent values of each number. nobs keeps this history in memory only. It writes nothing to disk, so the history starts again each time the screen opens and each time you open another environment. When the screen opens, nobs fills the history for the whole time window, at first the last 30 minutes. Then it asks for the window again every 15 seconds, so the graphs move with the time. `-` halves the window and `+` doubles it, between 1 minute and 24 hours. These keys work in the overview tab and the timeline tab of a device and in the observability workbench, and all of them use the same window. A new window fills the history at once.

### What nobs finds in the metrics

nobs asks the metrics service which kinds of data it has for the devices of the source of truth. The one kind is BGP sessions. A kind with data gets its column in the metrics view and its section in the device overview. A kind with no data gets nothing: no column, no empty section and no error. For example, in a lab without BGP, the metrics view has no `BGP SESSIONS UP` column, and the health of a device comes from its interfaces. `nobs environment show` lists what it found in its `found` row, interfaces included (see [The commands of an environment](#the-commands-of-an-environment)). nobs finds the data by the names in the map of names (see [The map of names](#the-map-of-names)).

### Actions

An action is a nobs command that the screen runs for you. This table lists every action:

| Key | Where it works | Command it runs | When you press the key |
|---|---|---|---|
| `u` | the services workbench of an environment with a `nobs.toml`, with the focus on the services list or on the overview or logs tab | `nobs --environment <environment folder> up` | runs at once; asks `Start every service of <environment>? y/n` only when the rule asks first |
| `d` | the same as `u` | `nobs --environment <environment folder> down` | asks `Stop every service of <environment>? y/n` |
| `X` | the same as `u` | `nobs --environment <environment folder> destroy` | asks `Destroy every service of <environment>, which removes the environment's volumes? y/n` |
| `R` | the same as `u` | `nobs --environment <environment folder> workshop reset` | asks `Reset <environment>, which clears silences, maintenance and flap scenarios? y/n` |
| `p` | the same as `u` | `nobs --environment <environment folder> workshop preflight` | asks `Run the workshop check on <environment>, which flaps srl1, leaves it in maintenance and can take 13 minutes? y/n` |
| `s` | the same as `u` | `nobs --environment <environment folder> status` | runs at once |
| `b` | the services workbench, on a service row of an environment or a chapter | `nobs --environment <folder> restart <service>`; for a chapter, `nobs --environment <folder> docker restart -s <chapter> <service>` | asks `Restart <service>? y/n` |
| `t` | the services workbench, on a service of an environment or a chapter, when the environment allows writes | `nobs --environment <folder> exec <service> sh`; for a chapter, `nobs --environment <folder> docker exec -s <chapter> <service> sh` | opens the shell in the terminal tab at once |
| `m` | the devices workbench of an environment with a `nobs.toml`, with a device selected; with `backend = "file"` the command fails, because a file cannot hold the flag | `nobs --environment <environment folder> maintenance -d <device> --state`, or `--clear` when the device is in maintenance | asks `Set maintenance on <device>? y/n`, or `Clear maintenance on <device>? y/n` when the device is in maintenance |
| `g` | the devices workbench of a book lab or of a lab without a `nobs.toml`, with a device selected | `nobs --environment <lab folder> device fetch <device>` | asks for a missing login, then runs; a good answer goes to the Config tab |
| `s` | the same as `g` | `nobs --environment <lab folder> device run <device> "<command>"` | asks on the key line for a missing login, then for the command; `Enter` runs it, `Esc` cancels |
| `G` | the devices workbench of a book lab or of a lab without a `nobs.toml` | `nobs --environment <lab folder> device check` | asks for a missing login, then runs; fills the `SYNC` column and the Config tab of every device that answered |
| `P` | the same as `g`, when the device has an intended configuration, the text of `nobs device render` | `nobs --environment <lab folder> device push --yes <device>` | asks `Push the intended configuration (<n> lines, <k> missing) to <device>, which changes its running configuration? y/n`, with `, state not known` in place of `, <k> missing` when the last fetch failed, and neither when no fetch is known; after `y`, asks for a missing login, then runs; sends the intended configuration in one commit, then fetches the device again and fills its `SYNC` cell and Config tab |
| `F` | the devices workbench, with a device selected, in the list or on any tab: over SSH in a book lab or in a lab without a `nobs.toml`, when the device's kind has a driver (see [Device](#device)), or in an environment with simulated devices; not on an interface whose role in the source of truth is `loopback`, where pressing `F` only shows `flap is not offered on a loopback interface` on the key line | over SSH, `nobs --environment <lab folder> device flap --yes <device> <interface>`, with `--delay` and `--count` when you change the form; in the simulator, `nobs --environment <environment folder> flap-interface --yes -d <device> -i <interface>` with `--up-duration`, `--down-duration` and `--duration` | opens a form in a box: the interface, the seconds down and the times; it shows 5 seconds and 1 time over SSH, 60 seconds and 2 times in the simulator; the interface is the selected row of the Interfaces tab, elsewhere `←` `→` choose it; `Tab` goes to the next field and `Esc` cancels; over SSH, `Enter` asks `Flap <interface> on <device>: down for <n> seconds, <k> times? y/n`, and `y` asks for a missing login, then runs; in the simulator, `Enter` runs at once, and asks this question only when the rule asks first; over SSH, on the row of an interface nobs refuses, such as `mgmt0` on SR Linux, no form opens and the key line shows why, for example `nobs: flap <device>: mgmt0 is the management interface` |
| `D` | the lab workbench, with a chapter selected | `nobs --environment <lab folder> lab deploy --sudo-no-prompt -s <chapter>` | asks `Deploy chapter <chapter>, which takes the other chapters' services down? y/n` |
| `X` | the same as `D` | `nobs --environment <lab folder> lab destroy --sudo-no-prompt -s <chapter>` | asks `Destroy chapter <chapter>, which removes the chapter's volumes, every node and the other chapters' services? y/n` |
| `P` | the lab workbench; it acts on the whole lab, so it needs no chapter | `nobs --environment <lab folder> lab purge --sudo-no-prompt` | asks `Purge the book lab <lab>, which takes every scenario down and removes their volumes? y/n` |
| `R` | the same as `D` | `nobs --environment <lab folder> lab prepare --sudo-no-prompt -s <chapter>` | asks `Prepare chapter <chapter>, which takes every scenario down first? y/n` |
| `U` | the same as `D`; it acts on every service of the chapter | `nobs --environment <lab folder> lab update -s <chapter>` | asks `Update chapter <chapter>, which recreates every service of the chapter and its unnamed volumes, and takes the other chapters' services down? y/n` |
| `B` | the same as `U` | `nobs --environment <lab folder> lab rebuild -s <chapter>` | asks `Rebuild chapter <chapter>, which takes the other chapters' services down? y/n` |
| `S` | the same as `D` | `nobs --environment <lab folder> lab show --sudo-no-prompt -s <chapter>` | runs at once |
| `D` | the lab workbench of a folder with `nobs_project.yml` | `nobs --environment <lab folder> project deploy --sudo-no-prompt` | asks `Deploy the lab <lab>, which writes the files under containerlab/ first? y/n` |
| `D` | the lab workbench of a lab with a topology file and no `nobs_project.yml` | `nobs --environment <lab folder> containerlab deploy --sudo-no-prompt` | asks `Deploy the containerlab topology of <lab>? y/n` |
| `X` | the lab workbench of a folder with `nobs_project.yml` or of a lab with a topology file | `nobs --environment <lab folder> containerlab destroy --sudo-no-prompt` | asks `Destroy the containerlab topology of <lab>, which removes every node of the lab? y/n` |
| `R` | the lab workbench of a folder with `nobs_project.yml` | `nobs --environment <lab folder> project render` | runs at once; asks `Write the containerlab files of <lab>? y/n` only when the rule asks first |
| `S` | the same as this `X` | `nobs --environment <lab folder> containerlab inspect --sudo-no-prompt` | runs at once |

In the questions of `P` and `R`, a scenario is a chapter of the book lab, not a Sonda scenario (see [The lab workbench](#the-lab-workbench)).

The screen runs the same nobs program you started, as a separate program, with the same environment variables as the screen. It is the same command you would type yourself (see [The commands of an environment](#the-commands-of-an-environment), [sot load, sot schema and maintenance](#sot-load-sot-schema-and-maintenance) and [Book lab](#book-lab)). The key line shows the hint of an action, for example `u up`, only where the action works. It shows the hints in the order of the table, but it holds at most six hints, so most actions are not on it. A hint that does not fit is left out whole, never cut. The action menu (`a`) lists every action that works on the selected thing, and the second `?` lists every action of the workbench.

Every action of the screen passes the rule of `nobs.toml` (see [Actions and the rule](#actions-and-the-rule)), and so do the loads and deletes of the Sonda tab. After its name, each row of the action menu says what happens when you choose it: `write · runs at once`, `write · asks first`, `write · asks in a form` (the flap form), `write · cannot run here` or `write · denied` (and the same words after `read` for a read). A row shows only one of them: a denied row says `denied`, then a row that cannot run here says `cannot run here`, with the reason in a dim line below it, and only then a row says how it starts. A denied row has the deny text in a dim line below it. Its key runs nothing and shows the deny text. When the rule asks first, the screen asks `y/n` before it runs the action, also for an action that runs at once in the table. The two shells of `t` open the terminal at once; in the terminal, nobs asks the question of the rule before the shell starts.

An action that asks in the table runs only after you say yes. One case is different: a simulated flap runs when you press `Enter` in its form, and asks only when the rule asks first. Under `write = "ask"`, every action that changes something asks. The box of the question shows the question, then the command in dim text, with only the name of its folder. For example, at 60 columns:

```
╭ question ────────────────────────────────────────────╮
│ Destroy every service of nobs-t-packt, which removes │
│ the environment's volumes? y/n                       │
│ nobs --environment packt destroy --yes               │
╰──────────────────────────────────────────────────────╯
```

A command that does not fit in the box is left out, and a question that is too long for the box ends with `…`.

Only `y` runs the action. Any other key runs nothing, and the key line says `not run:` and the command without its `--environment` folder and without `--yes`, for example `not run: down`.

`s` of the services workbench, `g` and `S` only read. `R` in a folder with `nobs_project.yml` only writes the files that `nobs project render` writes. These four ask a `y/n` question only when the rule asks first. Otherwise they start at once, and their output shows in the run pane. `g` and `G` first ask for a missing device login (see [Device](#device)). `s` of the devices workbench asks for a missing login and then for a command on the key line.

Some keys refuse:

- `u`, `d`, `X`, `R`, `p` or `s` in the services workbench, on a chapter, shows `<key> <hint> needs an environment with a nobs.toml; a chapter has its actions in the lab workbench`, for example `u up needs an environment with a nobs.toml; a chapter has its actions in the lab workbench`. On a labcli lab or on `sonda only`, it shows `<key> <hint> needs an environment with a nobs.toml`, for example `u up needs an environment with a nobs.toml`.
- `m` does nothing in a book lab, nor when the device list is empty. `g`, `s`, `G`, `P` and `t` of the devices workbench start nothing in an environment with a `nobs.toml` that is not a book lab: the key line gives the reason, for example `needs a lab with nodes that nobs reaches over SSH`.
- Only one action runs at a time. While an action runs, a key that could start another action shows `one action at a time: <action> is running`, for example `one action at a time: packt up is running`. Only `t` still works: it opens its shell in the terminal tab. A key that cannot act here does what this list says, also while an action runs.

In the sonda tab, with the focus on the tabs or on the right panel, `d` does not take the stack down. It asks to delete the selected scenario (see [The Sonda tab](#the-sonda-tab)).

When the action starts, the run pane opens by itself, without the focus; `o` moves the focus to it while it is open as a box, to read the whole output. The title of the pane shows the command without its `--environment` folder, after the name of the stack for `u`, `d`, `X`, `R`, `p` and `s` of the services workbench, for example `packt up`, and its state: `running 12s` while it runs, then the end and how long it took:

| End | Colour | Meaning |
|---|---|---|
| `exit 0` | green | the command worked |
| `exit N` | red | the command failed with exit code `N` |
| `stopped` | yellow | you stopped it with Ctrl-C |
| `not stopped` | red | you stopped it, but a program it started still runs (see below) |

The pane starts with the command line, `$ nobs --environment <folder> …`. A long command line wraps onto more than one row. Under it come the lines the action prints, as they come. A line that starts with `nobs:` is red. A long line, and a long command line, breaks between words; only a word longer than the row breaks at the row's end. The pane shows the whole command line, and under it the newest output, when the whole command line and the newest output line fit together. When they do not, the pane shows only the newest output rows, so the oldest line in view may show only its end. Without the focus, the pane gives way to the workbench: it takes only the rows the workbench does not need to show its selected row, and with fewer than 3 rows it folds to the one run line. When the full text of a timeline row is open, the pane without the focus also leaves room for two rows of that text. `o` moves the focus to the pane while it is open as a box, and the pane with the focus draws the accent border and grows to show all its rows, up to the whole middle of the screen. With the focus, `j`, `k` and the arrow keys scroll it one row at a time and the bottom border counts the hidden rows, for example `↑3 ↓12`. Scrolling up pauses the pane: the rows you read stay while new lines come. `f`, or a move to the last row, follows the newest line again. The pane keeps the last 2,000 lines of an action. With the focus in the pane an action key runs nothing, and the key line says why, for example `g fetch: Esc back to the list first`. The pane holds only the lines of the last action. `o` opens the pane and gives it the focus, and a second `o` folds it. `Esc` folds it too and gives the focus back to the list. While the full text of a timeline row, a question or the flap form is open, `Esc` closes that first, and the title of the pane does not show `Esc fold`. The pane never takes the focus by itself. When an action ends with `exit 0` and the pane does not have the focus, the pane folds by itself 5 seconds later; after any other end it stays open. To fold the pane is to close it back to the one run line. When the screen cannot start nobs, the pane shows `nobs: cannot run nobs: <error>` and ends with `exit 1`.

An action that worked, at 100 columns:

```
╭ run  autocon5 up  exit 0  41s ───────────────────────────────────────────────────────── Esc fold ╮
│$ nobs --environment /home/me/ws/autocon5 up --yes                                                │
│ Container autocon5-grafana-1  Starting                                                           │
│ Container autocon5-grafana-1  Started                                                            │
│                                                                                                  │
│                                                                                                  │
│                                                                                                  │
│                                                                                                  │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
```

An action that failed:

```
╭ run  lab deploy --sudo-no-prompt -s ch1  exit 1  2s ─────────────────────────────────── Esc fold ╮
│$ nobs --environment /home/me/book-lab lab deploy --yes --sudo-no-prompt -s ch1                   │
│nobs: lab deploy: node containers already exist (clab-nobs-t-book-nobs-t-srl1,                    │
│clab-nobs-t-book-nobs-t-srl2); run nobs lab destroy first                                         │
│                                                                                                  │
│                                                                                                  │
│                                                                                                  │
│                                                                                                  │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
```

When an action does not end with `exit 0`, its row gets the mark `!` in front: the stack, the device or the chapter. `P` on the lab workbench, and the keys of a lab without chapters, act on the whole lab, so they mark no row. `F` acts on an interface, but it marks the row of its device, and a flap on that device that ends with `exit 0` clears the mark. On the selected row, `!` takes the place of `▌`. The mark stays until an action on that row ends with `exit 0`, or until `G` gets a good answer from that device. It lasts until you open another environment or close the screen.

Ctrl-C while an action runs stops it. The title shows `stopping`. The screen starts each action in its own process group: a process group is a program together with every program it starts. The screen sends an interrupt to the whole group. If the group has not ended 5 seconds later, the screen kills it. When the whole group has ended, the title shows `stopped`. Ctrl-C when no action runs closes the screen. An interrupt sent to nobs from outside, for example with `kill -INT`, does not close the screen.

A program started with `sudo` runs as root, the administrator account of the machine, not as you. The screen runs as you, and the system does not let you stop a program that runs as root. So the screen's interrupt and kill might not reach that program. When a program of the group still runs 2 seconds after the kill, the title shows `not stopped`, and the pane shows a red line with the number of the group:

```
nobs: the action did not stop: a program it started is still running in process group <group>
```

You can stop that group yourself with `sudo kill -- -<group>`.

`q` while an action runs asks `an action is running: stop it and quit? y/n`. Any key but `y` keeps the action running. `y` stops it as Ctrl-C does, waits for its end, gives the terminal back and exits with 0. When the end is `not stopped`, nobs prints the `nobs: the action did not stop: …` line on stderr and exits with 1.

### Colours

The screen takes all its colours from one theme. The theme gives each kind of thing one role: text, dim text, the accent colour, good, warning, bad, the border of a box, the border of the box with the focus, the background, and the surface of a selected row.

How many colours the screen uses depends on the terminal. nobs looks at three variables once, when the screen opens, in this order:

| Variable | Value | Colours |
|---|---|---|
| `NO_COLOR` | set and not empty | no colour at all |
| `COLORTERM` | `truecolor` or `24bit` | full colour |
| `TERM` | holds `256color` | 256 colours |
| none of these | | the 16 colours of the terminal |

With full colour, the screen paints its own dark background and uses soft colours: blue for the accent, green for good, yellow for warning, red for bad. With 256 colours it paints the background too and uses the nearest of the 256. With 16 colours it keeps the terminal's own background and text colour; the accent is cyan, and dim text uses the terminal's dim style. With `NO_COLOR` the screen shows no colour; bold, underline and reverse still tell the parts apart.

What you see:

| Part | Look | Without colour |
|---|---|---|
| a box | rounded corners and a dim border | rounded corners and a dim border |
| the box with the focus | an accent border and an accent bold title | a bold border and a bold title |
| the selected row | a filled surface and bold text | reverse and bold |
| the ` nobs ` mark | dark text on an accent block, bold | reverse |
| the open tab | dark text on an accent block, bold | reverse, between `[` and `]` |
| the open workbench | accent, bold and underlined | bold and underlined |
| the environment block and the other workbenches | a dark grey block | plain |
| a table header | bold and dim | bold and dim |
| a key hint | the key in accent and bold, its words dim | the key in bold, its words dim |
| a state word | a mark before it, both in green, yellow, red or dim (see below) | the mark before it, plain |

Every state word has a mark. One table in nobs gives each word its mark and its colour, so the screen and the commands (see [Output on a terminal](#output-on-a-terminal)) show a word the same way:

| Mark | ASCII | Meaning | Examples |
|---|---|---|---|
| `●` green | `*` | good | `ok`, `up`, `running`, `established`, `in sync` |
| `●` yellow | `*` | warning: not good yet, or not as intended | `warn`, `degraded`, `maintenance`, `paused`, `active`, `http 503` |
| `●` red | `*` | bad | `down`, `failed`, `exited`, `dead` |
| `○` dim | `o` | unknown, or nothing to judge | `?`, `—`, `stopped`, `finished`, `created` |
| `▲` | `^` | an alert: red when firing or critical, yellow for a warning, dim when silenced or inhibited | `firing`, `critical`, `warning`, `silenced` |
| `✓` green | `+` | a check passed | a line of `nobs preflight` |
| `✗` red | `x` | a check failed | a line of `nobs preflight` |

A word that the table does not know gets `○`. The locale is the setting that tells programs which language and which characters the terminal uses. nobs reads the first of `LC_ALL`, `LC_CTYPE` and `LANG` that is set and not empty. When that value holds `UTF-8` or `utf8`, in any case, nobs uses the marks of the first column. Otherwise, and when none of the three is set, it uses the ASCII marks.

With the UTF-8 marks, the screen adds an emoji where it carries meaning: `🔥` before a firing alert in the alerts view of the observability workbench, and `🔧` for a device in maintenance; set `NOBS_EMOJI=0` to turn them off.

### Keys

| Key | What it does |
|---|---|
| `1` `2` `3` `4` | open the workbench whose number stands in front of its name; `3` is observability, or the lab workbench in a lab with containerlab nodes, where observability is `4` |
| `Tab` `Shift-Tab` | open the next or the previous tab of the right side: in the services workbench `overview`, `logs`, `terminal` (while a shell is open) and `scenarios`, when the tab line shows; in the devices workbench the tabs of the device, also from the device list; in the observability workbench the views `alerts`, `logs` and `metrics`; in the lab workbench, which has no tabs, move the focus from the chapters to the nodes, then to the overview, then back to the chapters (`Shift-Tab` goes the other way), and in a lab without chapters between the nodes and the overview; where there are no tabs, the key line says `no tabs here`; in a workbench with tabs, while the run pane has the focus, the key line says to fold the pane first |
| `j` `k` and the arrow keys | move the selection: the service in the services list, the scenario in the sonda tab, the row in the chooser; in the devices workbench, the device in the list and then the alert in the alerts box, the row in the interfaces tab and the row in the timeline tab; in the lab workbench, the chapter or the node; in the observability workbench, the alert in the table, or the mark in the logs view; in the overview tab of a device, in the box of a timeline row, in the overview of the lab workbench and in the right panel of the sonda tab, move the text by one line; scroll a log and the Config tab; in a log that follows, the key that leaves the newest line pauses it first, and `f` follows again; a log with only one line keeps following; with the focus in the run pane, scroll it by one row |
| `PgUp` `PgDn` | wherever `j` and `k` move, move one page: the rows the box shows, less one, so the last row you saw stays on the screen |
| `[` `]` | open the previous or the next tab, like `Shift-Tab` and `Tab`, when the focus is on the tabs, or on the right panel of the sonda tab; the devices workbench has four tabs, six in a book lab and in every lab without a `nobs.toml`; in the observability workbench, open the previous or the next view |
| `t` | in the devices workbench of a book lab or of a lab without a `nobs.toml`: open the terminal tab of the selected device and type in it; on a closed session, connect again; in the services workbench, open a shell in the selected service |
| `b` | in the services workbench, on a service row: ask to restart the service |
| `→` `l` `Enter` | go in: in the list, move the focus to the tabs; in the overview tab, open the logs of the selected service; in the sonda tab, move the focus to the right panel; in the chooser, open the row, or say why a refused environment does not open; in the lab workbench, move the focus from the chapters to the nodes, and from the nodes nothing opens; in the devices workbench, on a device move the focus to the tabs and keep the tab that is shown, on an alert select its device and open the timeline tab, and in the timeline tab open the full text of the row; in the observability workbench, on an alert that names a device of the lab, open that device in the devices workbench, on its timeline tab; in the paused logs view, on a line of a device of the lab, open that device in the devices workbench, on its logs tab; where nothing opens, the key line says `nothing to open here`; a text or a filter you are typing keeps its own keys, and there `Enter` confirms it; in the flap form `Enter` confirms the form, and in a `y/n` question it answers no |
| `/` | filter the devices by name, the alerts by name, device, severity or state, or the lines of the log or of the Config tab; while you type, `Enter` keeps the filter and `Esc` clears it; when the filter hides the selected device, the selection moves to the first row shown, and the right side follows; when the filter shows no row, the selection stays |
| `r` | ask for new data now; in the sonda tab, ask the server for the list |
| `n` | in the sonda tab, ask for the path of a scenario file |
| `f` | on a service, open its logs tab; in a log, pause it or follow it again, also in the logs tab of the devices workbench and in the logs view of the observability workbench; with the focus in the run pane, follow the newest line again |
| `-` `+` | in the overview tab, in the timeline tab and in the observability workbench, halve or double the time window, between 1 minute and 24 hours; the logs tab, the logs view and the graphs use the same window |
| `u` `d` `X` `R` `p` `s` | in the services workbench of an environment with a `nobs.toml`: run `nobs up` at once, ask to run `nobs down`, `nobs destroy`, `nobs workshop reset` or `nobs workshop preflight`, or run `nobs status` at once; `down` removes the containers and keeps the volumes (see [Actions](#actions)); in the sonda tab, `d` asks to delete the selected scenario |
| `m` | ask to set or clear the maintenance flag of the selected device |
| `g` `s` `G` `P` `F` | in the devices workbench of a book lab or of a lab without a `nobs.toml`: `g`, `s` and `G` ask for a missing login first; then `g` runs `nobs device fetch` on the selected device and opens the Config tab, `s` asks for a command on the key line and runs `nobs device run` on it, and `G` runs `nobs device check` on every device and fills the `SYNC` column; `P` asks a yes, then a missing login, and runs `nobs device push` on the selected device; `F` opens a form to flap an interface of the selected device, but not a loopback, then asks a yes and a missing login, and runs `nobs device flap`; in an environment with simulated devices, `F` opens the form too, and `Enter` runs `nobs flap-interface` (see [Actions](#actions)) |
| `v` `n` `N` | in the Config tab, when the lab has a template for the device's kind: switch the view; move to the next or the previous difference |
| `D` `X` `P` `R` `U` `B` `S` | in the lab workbench: ask to deploy, destroy, prepare, update or rebuild the selected chapter, or to purge the whole lab; `S` shows the chapter at once (see [Actions](#actions)) |
| `D` `X` `R` `S` | in the lab workbench of a lab without chapters: ask to deploy or destroy the nodes, write the files at once (only with `nobs_project.yml`), or show the nodes at once (see [A project folder or a hand-written topology](#a-project-folder-or-a-hand-written-topology)) |
| `y` | answer yes to the open question; any other key answers no |
| `o` | when the run pane is closed, open it and give it the focus; when it is open, give it the focus; when it has the focus, fold it and give the focus back to the list |
| `a` or space | open the action menu of the selected thing (see [Moving around](#moving-around)) |
| `x` | close the red error line |
| `?` | show the keys that work now, in the groups `move`, `open` and `act`; a second `?` shows every key and action this lab can use, and a third `?` closes them; while they are open they cover the run pane too, a running action keeps going, and the pane is back when they close; when every key does not fit, `j`, `k`, the arrow keys, `PgUp` and `PgDn` scroll them, also after the terminal changes size, and the key line says `j/k more`; the bottom border counts the hidden rows |
| `←` `h` `Esc` | go out: close the keys or the action menu, answer no to a `y/n` question or clear the filter you are typing; else close the full text of a timeline row; else fold the run pane, and give the focus back to the list if the pane had it; else close the logs, or move the focus back to the list; in the lab workbench, back one box; at the top the key line says `already at the top`; a question, the flap form or a filter you are typing keeps its own keys, and there `Esc` closes it |
| `q` and Ctrl-C | close the screen and give the terminal back as it was; while an action runs, Ctrl-C stops it and `q` asks first; while a terminal session is open, `q` asks first and Ctrl-C closes it with the screen; while you type in the terminal tab, both go to the device |

While a question or a filter is open, `q` is typed or answers the question, and Ctrl-C still closes the screen, or stops the action that runs.

### Errors

When a data call fails, the screen keeps the last good data and shows one red line under the dim line: `<source>: <error>  <n>s ago`. The source is `ps <stack>` when the container list of a stack fails, and `config <stack>` when the list of services it defines fails (in both cases the stack then shows `?`, and the line of a stack outside the open folder shows only in the chooser). When only `config <stack>` fails, the services table still shows the containers from the new `ps` answer, but not the rows with `—`, because nobs does not know which services the file defines. It is `docker logs` when the log call fails, and the error then starts with the name of the service. In the devices workbench the source is `sot`, `metrics`, `alerts`, `logs` or `flows`, the five kinds of data it asks for. In the lab workbench the source is `nodes` when `docker ps -a` or the topology file fails. A value whose source did not answer shows `?` and never its last value: `HLTH` shows `unknown` and the live states show `?` when the metrics service failed, and `ALRT` shows `?` when the alerts service failed. Apart from that, the lists and lines already shown stay on the screen until the next answer. The error is the last line Docker wrote on stderr, or `exit <code>` when it wrote nothing, or `cannot run docker: <error>` when Docker cannot start, or `cannot read ps output: <error>`. The sonda tab shows its own errors on its top line. When a part of nobs that gathers data stops, the line reads `<part>: polling stopped  <n>s ago`, where the part is `ps`, `health`, `docker logs`, `sonda`, `poll`, `sot`, `metrics`, `alerts`, `logs`, `flows` or `nodes`. When more than one source fails, the line shows the one that failed first, with its newest error and age. It stays until that source answers again or you press `x`. Then the source that failed next shows. A `ps` or `config` line also goes away when the next call of the same kind for that stack works.

### Size

The screen needs a terminal of at least 60 columns and 15 rows. A smaller terminal shows `terminal too small: needs 60 columns and 15 rows`, and only `q` and Ctrl-C work until you make it larger. A question that is open waits until then. While an action runs or a terminal session is open, `q` does nothing there. Below 80 columns the services list is 23 columns wide. From 80 columns it takes half the width plus 4 columns, so the right side has 36 columns at 80 and 46 at 100. On a screen wider than 108 columns, the list takes more when its columns need it, but it leaves at least 50 columns for the right side. From 100 columns the layout is wider: the services list has room for more columns, for example `AGE`. In the devices workbench, the device list grows from 23 to 42 columns and adds the `KIND` and `SYNC` columns. At about 150 columns, or more when the names are long, it is wide enough for all its columns (46 columns with short names), and its titles are `HEALTH` and `ALERTS` in place of `HLTH` and `ALRT`. The alerts box puts the name of the alert before the device and adds the state, and the age when there is room. The tab `Ifaces` is written `Interfaces`. When a list has no room for all its columns, other columns leave before a name is cut, so `KIND` can be missing at 100 columns, and `ALRT` at 60. Each row of the lists of devices, services, nodes and chapters always keeps the mark of its state; the word after it can be cut or leave. In the interfaces list, only the mark under `OPER` always stays: `INTENT`, `PEER`, `BGP` and `ADMIN` can leave, in this order. The dim line, the red error line, the run line and the top line of the Sonda tab are cut only between words, with `…` in place of the words that leave. Most other texts, such as a name, a value or a log line, are cut after the last letter that fits, followed by `…`, for example `expected est…`. A key hint is never cut: the key line leaves out the hints that do not fit.

### Exit codes

| Case | Exit code |
|---|---|
| `q` or Ctrl-C on the screen, also after you opened a row of the chooser | 0 |
| `q` and then `y` while an action runs, and the action stops | 0 |
| `q` and then `y` while an action runs, and the action ends `not stopped` | 1, after `nobs: the action did not stop: a program it started is still running in process group <group>`; nobs gives the terminal back first |
| `q` or Ctrl-C in the chooser that nobs starts with | 1, after one line that says why no environment is open (see [Starting the screen](#starting-the-screen)) |
| plain `nobs` without a terminal | 2, after the help on stderr |
| `nobs tui` without a terminal | 1, after `nobs: the screen needs a terminal` |
| the terminal fails while the screen is open | 1, after `nobs: the screen failed: <error>`; nobs gives the terminal back first |
| nobs cannot read the `nobs.toml` of the folder it starts in, of a folder above it or of the named folder, or the `.env` file of a lab, or `--environment` or `NOBS_ENVIRONMENT` names no lab | 1, after `nobs: <reason>`, before the screen opens |

### A capture

This is the test frame of the screen at 60 columns and 15 rows, with made-up data. It shows the services workbench of an environment named `autocon5`. The services list is on the left. The overview of the selected service, `grafana`, is on the right.

```
 nobs   autocon5   1   2 services   3            m○? l● a○?
 autocon5 › services › grafana               ? help  q quit
╭ services 7 of 7 up ─╮╭ grafana ──────────────────────────╮
│   SERVICE           ││ Overview   Logs                   │
│▌● grafana          ›││                                   │
│ ● prometheus       ›││ image    —                        │
│ ● loki        down ›││ role     grafana                  │
│ ● alertmanager     ›││ state    running   since 41s      │
│ ● infrahub     503 ›││ version  —                        │
│ ● prefect          ›││ health   ● last result ok · /api/…│
│ ● sonda            ›││ Ports                             │
│                     ││ 3000/tcp   http://localhost:3000  │
╰─────────────────────╯╰────────────────────────────── ↓2 ─╯
 run  no action has run yet · a actions
 Tab next tab  Enter open  j/k move  a actions  ? help
```

## Commands

Each `docker` command of labcli and netobs has the same name in nobs, and so does each `containerlab` command of labcli. The seven `lab` commands of nobs have the same names as in netobs. netobs has no `containerlab` commands, so its cell is empty in those rows. labcli has no `lab` commands, so its cell is empty in the `lab` rows. The two `utils` commands of nobs have the same names as in netobs, and labcli has no `utils` commands. The two `project` commands are nobs's own: neither labcli nor netobs has them, and the shape of `nobs_project.yml` comes from the project file of labby. There are seven `device` commands. `nobs device flap` takes the place of `netobs utils device-interface-flap`. The other six are new in nobs, so their labcli and netobs cells are empty.

| labcli X | netobs X | nobs X |
|---|---|---|
| `labcli docker build` | `netobs docker build` | `nobs docker build` |
| `labcli docker pull` | `netobs docker pull` | `nobs docker pull` |
| `labcli docker exec` | `netobs docker exec` | `nobs docker exec` |
| `labcli docker debug` | `netobs docker debug` | `nobs docker debug` |
| `labcli docker start` | `netobs docker start` | `nobs docker start` |
| `labcli docker stop` | `netobs docker stop` | `nobs docker stop` |
| `labcli docker restart` | `netobs docker restart` | `nobs docker restart` |
| `labcli docker logs` | `netobs docker logs` | `nobs docker logs` |
| `labcli docker ps` | `netobs docker ps` | `nobs docker ps` |
| `labcli docker destroy` | `netobs docker destroy` | `nobs docker destroy` |
| `labcli docker rm` | `netobs docker rm` | `nobs docker rm` |
| `labcli docker update` | `netobs docker update` | `nobs docker update` |
| `labcli docker network` | `netobs docker network` | `nobs docker network` |
| `labcli containerlab deploy` | | `nobs containerlab deploy` |
| `labcli containerlab destroy` | | `nobs containerlab destroy` |
| `labcli containerlab inspect` | | `nobs containerlab inspect` |
| | `netobs lab deploy` | `nobs lab deploy` |
| | `netobs lab destroy` | `nobs lab destroy` |
| | `netobs lab purge` | `nobs lab purge` |
| | `netobs lab show` | `nobs lab show` |
| | `netobs lab prepare` | `nobs lab prepare` |
| | `netobs lab update` | `nobs lab update` |
| | `netobs lab rebuild` | `nobs lab rebuild` |
| | `netobs utils load-nautobot` | `nobs utils load-nautobot` |
| | `netobs utils delete-nautobot` | `nobs utils delete-nautobot` |
| | | `nobs project render` |
| | | `nobs project deploy` |
| | | `nobs device fetch` |
| | | `nobs device run` |
| | | `nobs device shell` |
| | | `nobs device render` |
| | | `nobs device check` |
| | | `nobs device push` |
| | `netobs utils device-interface-flap` | `nobs device flap` |

In `nobs docker exec`, the words after the service are passed to the container as separate arguments, and a flag meant for the command inside the container goes after `--`.

Build the Linux binary with `cargo build --release --target aarch64-unknown-linux-musl -p nobs-cli`; it runs inside the OrbStack Linux machine `clab` and uses the Docker engine of `clab`, and the two Docker engines on the Mac (the one of OrbStack and the one inside `clab`) do not share networks.

Once per machine, the Linux build needs two steps: `rustup target add aarch64-unknown-linux-musl` and `rustup component add llvm-tools`. The second one installs `llvm-ar`, a tool the build uses for the C code of the SSH library.

Run the `containerlab` commands inside the Linux machine `clab`, with the Linux binary: `orb -m clab <path> containerlab deploy`, where `<path>` is the full path of `target/aarch64-unknown-linux-musl/release/nobs`. nobs runs containerlab with `sudo` unless you give `--no-sudo`. By default, sudo does not pass on the variables of your shell. So nobs reads the topology file, finds each variable it uses as `${NAME}`, and tells sudo to keep it. Set such a variable inside `clab`, for example `orb -m clab env NAME=value <path> containerlab deploy`, or in the `.env` file of the lab folder (of the current folder when you give a `TOPOLOGY` file).

`nobs containerlab deploy`, `destroy` and `inspect` also take `--sudo-no-prompt`. With it, nobs fails instead of asking for a password when sudo needs one. nobs then runs containerlab as `sudo -n`, and first checks that `sudo` can run without a password. When it cannot, nobs runs nothing, prints the line below and exits with 1. With `--no-sudo`, `--sudo-no-prompt` changes nothing.

```
nobs: containerlab destroy: sudo needs a password and cannot ask for it here; run sudo -v in this terminal, then try again
```

### Output on a terminal

Some commands print a table or a list of checks. How they print it depends on where the output goes:

- On a terminal, when `NO_COLOR` is not set, the output is styled. It is a box with rounded corners and a title, with a bold header row. Each state word stands after its mark, in its colour (see [Colours](#colours)). When something is not good, one closing line under the box says so and what to do next.
- When the output goes into a pipe or a file, or `NO_COLOR` is set and not empty, nobs prints exactly the plain text that the rest of this file shows. This plain text is for scripts: it has no box, no marks and no colour codes, and its columns stay as they are.

How many colours the styled output uses follows `NO_COLOR`, `COLORTERM` and `TERM`, as on the screen (see [Colours](#colours)). When the locale is not UTF-8, the box is drawn with `+`, `-` and `|`, and the marks are the ASCII ones.

| Command | Title of the box | Marked column | Closing line, when something is not good |
|---|---|---|---|
| `nobs setup`, `nobs preflight` | `this machine` | every check, before its name: `✓ ok` passed, `● warn` warning, `✗ fail` failed | `Fix <checks>, then run nobs setup again.` when a check fails; after `nobs preflight`, the line names `preflight` instead of `setup` |
| `nobs status` | the name of the environment and the number of services, for example `packt · 3 services` | `STATE` | `<n> of <m> services are not up yet. Run nobs status again in a few seconds.`, with `is` when only one is not up; it takes the place of the plain line `Some services are not ready yet: …` |
| `nobs devices` | `devices` | none | none |
| `nobs alerts` | `alerts` | `State` | `<n> alerts firing. Run nobs to follow the alerts on the screen.` |
| `nobs silences` | `silences` | `State` | none |
| `nobs scenarios`, `nobs sonda list` | `scenarios` | `STATE` | none |
| `nobs environment list` | `environments`, with the header `NAME  TITLE  FOLDER` | none | none |
| `nobs environment show` | `environment` and the name, for example `environment · nobs-t-one` | none | none |
| the addresses after `nobs up` and `nobs restart` | `addresses` | none | none |

On a terminal, a time reads as a person says it: `12s`, `1m 37s`, `1h 2m` or `1d 3h`. This holds for the `Age` column of `nobs alerts`, the `Remaining` column of `nobs silences` and the `ELAPSED` column of `nobs scenarios` and `nobs sonda list`, and for the same times on the screen. The plain output keeps the forms its own sections give, for scripts.

For example, `nobs status` on a terminal, with Loki not up yet. The colours are left out:

```
$ nobs status
╭─ packt · 3 services ───────────────────────────────╮
│ SERVICE  ADDRESS                STATE              │
│ grafana  http://localhost:3000  ● ok               │
│ logs     http://localhost:3001  ● down (no answer) │
│ metrics  http://localhost:9090  ● ok               │
╰────────────────────────────────────────────────────╯
1 of 3 services is not up yet. Run nobs status again in a few seconds.
```

The same command in a pipe, `nobs status | cat`, prints the plain table of [status](#status).

## Actions and the rule

An action is one thing nobs can do, such as `up`, `restart`, `fetch` or `flap`. nobs keeps every action in one table. Each action is a read (it only looks) or a write (it can change something). Each action says what it acts on: the environment, a service, a device, an interface, an alert, a chapter or the lab. Each action also says its ways, how it gets the work done: in the simulator, over SSH, through the API of a service, with Docker, or on this machine. The commands of nobs, the keys of the screen and `nobs action run` all use this table.

`nobs action list` prints the table for the environment nobs finds. The `HERE` column says what would happen here: `yes`, `asks first`, or `no:` and the reason. Part of the table in an environment with simulated devices, a compose stack and no topology:

```
$ nobs action list
NAME     KIND   ON         WAYS       HERE
flap     write  interface  simulated  yes
fetch    read   device     none       no: needs a topology
restart  write  service    docker     asks first
```

`nobs action run NAME [ARGUMENTS]` runs an action by its name, with the arguments of its command. `nobs action run restart grafana` does what `nobs restart grafana` does. For `flap`, the environment picks the way: `nobs action run flap srl1 ethernet-1/1` runs `nobs flap-interface -d srl1 -i ethernet-1/1` when the devices are simulated, and `nobs device flap srl1 ethernet-1/1` when nobs reaches them over SSH.

### The rule

Before an action runs, nobs asks the rule of the environment. The rule gives one of three answers: run, ask first, or deny. A `nobs.toml` sets the rule in its `[actions]` block, with `read` and `write`, each `"allow"`, `"ask"` or `"deny"`:

```toml
[actions]
read = "allow"
write = "ask"
```

```
action ──► read or write? ──► the rule of the environment ──► run, or ask first for a confirm action
                                                          ├─► ask first ──► y, or --yes ──► run
                                                          └─► deny ──► nothing runs
```

Without an `[actions]` block, the kind of environment sets the rule. A block without a `write` key counts as no block for writes:

| Environment | read | write |
|---|---|---|
| a `nobs.toml` with an `[actions]` block | as the block says, else allow | as the block says, else the default of the rows below |
| a `nobs.toml` with `[services] host = "external"` and no `[actions]` block | allow | deny |
| a `nobs.toml` with `[devices] reach = "ssh"` and no `[actions]` block | allow | deny |
| an environment that runs on this machine (services by compose, devices simulated, or a local lab), a lab without a `nobs.toml`, or no environment | allow | allow |

`[actions] read` covers the read actions of the table: `status`, `logs`, `scenarios`, `fetch`, `check`, `silences`, `lab-show` and `containerlab-inspect`. A command that does the same thing as one of them follows the same rule: `nobs docker logs` follows `logs`, and `nobs sonda list` follows `scenarios`. Other commands that only show something, such as `nobs ps`, `nobs alerts`, `nobs devices`, `nobs device render` or `nobs project render --check`, are outside the rule and always run. In a terminal, `nobs action list` says this in its last line.

When the rule asks first and the input is a terminal, nobs prints the change as a question, for example `up every service in autocon5, with docker compose? y/n`. Only `y` is a yes. The global flag `--yes` answers yes for you. When the input is not a terminal and there is no `--yes`, nobs runs nothing and stops with the "needs a yes" line below.

A confirm action is a write that can remove data, take services down or change a device. Under `allow`, a confirm action still asks first, unless you add `--yes`. The confirm actions are `destroy`, `reset`, `workshop-preflight`, `restart`, `maintenance`, `push`, `flap` over SSH, `lab-deploy`, `lab-destroy`, `lab-purge`, `lab-prepare`, `lab-update`, `lab-rebuild`, `project-deploy`, `containerlab-deploy` and `containerlab-destroy`. A flap in the simulator does not ask. Under `ask`, every write asks first. Under `deny`, nothing runs.

When a `nobs.toml` exists but cannot be read, nobs refuses every write and prints the file's error, such as `nobs: <error in /home/me/autocon5/nobs.toml>`.

### Refusals

Each refusal goes to the standard error and ends nobs with 1. Nothing runs and nothing is sent.

| Refusal | What it means |
|---|---|
| `nobs: denied by nobs.toml: [actions] write = "deny" (/home/me/autocon5/nobs.toml)` | a write in an environment that denies writes; the line names the setting that decided and the file |
| `nobs: denied by nobs.toml: [actions] read = "deny" (/home/me/autocon5/nobs.toml)` | a read action of the table in an environment that denies reads |
| `nobs: denied by nobs.toml: [services] host = "external" and no [actions] block (/home/me/autocon5/nobs.toml)` | a write in an environment whose services run elsewhere and that has no `[actions]` block |
| `nobs: denied by nobs.toml: [devices] reach = "ssh" and no [actions] block (/home/me/autocon5/nobs.toml)` | a write in an environment that reaches its devices over SSH and has no `[actions]` block |
| `nobs: denied by nobs.toml: [services] host = "external" and no write key under [actions] (/home/me/autocon5/nobs.toml)` | the same, when the environment has an `[actions]` block without a `write` key |
| `nobs: denied by nobs.toml: [devices] reach = "ssh" and no write key under [actions] (/home/me/autocon5/nobs.toml)` | the same, when the environment has an `[actions]` block without a `write` key |
| `up every service in autocon5, with docker compose`, then `nobs: needs a yes; run it in a terminal, or add --yes` | the rule asks first, the input is not a terminal, and there is no `--yes` |
| `nobs: up: not done` | the rule asked first and the answer was not `y`; the action name changes with the action |
| `nobs: flap cannot run over SSH on srl1 (no topology); it can run: simulated` | `nobs device flap` goes over SSH, but nobs cannot reach the device that way here |
| `nobs: flap cannot run in the simulator on srl1 (reach = "ssh" in nobs.toml); it can run: over SSH` | `nobs flap-interface` goes through the simulator, but the `nobs.toml` says the devices are reached over SSH |
| `no: needs a topology` | in the `HERE` column of `nobs action list`: the action needs a topology file, and the environment has none |

## Where nobs runs from

Most commands work on one environment. Its folder is called the lab folder here. You do not have to be inside the lab folder: nobs looks for it, starting from the folder you are in.

nobs knows five kinds of lab folder:

| Kind | How nobs knows it |
|---|---|
| An environment with a `nobs.toml` | the folder holds a `nobs.toml` file (see [The environment file](#the-environment-file)) |
| The book lab | the folder holds a `chapters/` folder and the file `containerlab/lab.yml` |
| A project | the folder holds a `nobs_project.yml` file |
| A labcli lab | the folder holds a `docker-compose.yml` file |
| A lab with only a topology | the folder holds the file `containerlab/lab.clab.yaml` or `containerlab/lab.clab.yml` |

nobs takes the nearest `nobs.toml` upward, else the nearest book lab, else the nearest `nobs_project.yml`, else the nearest `docker-compose.yml`, else the nearest `containerlab/lab.clab.yaml` or `containerlab/lab.clab.yml`. A lab with only a topology is a labcli lab without a compose file. Upward means the current folder first, then its parent folder, then the parent of that, up to the top. nobs looks for one kind at a time, so a `nobs.toml` higher up wins over a `docker-compose.yml` lower down. For example, inside `chapters/ch1` of the book lab, the `docker-compose.yml` of that chapter does not make the chapter folder a labcli lab: nobs finds the book lab above it.

Every lab folder is an environment (see [The commands of an environment](#the-commands-of-an-environment)). A folder with a `nobs.toml` gets its source of truth from the `[sot]` block. A folder without one gets a `"file"` source of truth from a file it already has:

| Kind | Source of truth |
|---|---|
| The book lab | `containerlab/lab_vars.yml` |
| A project | `nobs_project.yml` |
| A labcli lab, or a lab with only a topology | `containerlab/lab_vars.yml` when it exists, else the topology file when it exists, else none |

Such an environment is named after its folder, and its `reach` is `"ssh"`. The file may have any of the three shapes in [The environment file](#the-environment-file). In a folder with none of these files, `nobs devices` prints the header line with no device, then the line `no source of truth file here; add containerlab/lab_vars.yml or a nobs.toml with a [sot] block`, and exits with 0.

To name the lab folder yourself, give `--environment PATH`, or set the variable `NOBS_ENVIRONMENT` in the shell. `-e PATH` is the short form of `--environment PATH`. `--environment` wins over `NOBS_ENVIRONMENT`, and an empty `NOBS_ENVIRONMENT` counts as not set. `nobs docker`, `nobs containerlab`, `nobs lab`, `nobs project`, `nobs device` and the [commands of an environment](#the-commands-of-an-environment), such as `nobs up` and `nobs status`, then use that folder only. `nobs environment list` also looks in other places (see [The commands of an environment](#the-commands-of-an-environment)). It and the commands of an environment still stop on a `nobs.toml` they cannot read above the current folder. nobs reads `NOBS_ENVIRONMENT` from the shell only, not from a `.env` file. `--environment` may come before or after the command: `nobs --environment PATH ps` and `nobs ps --environment PATH` both work.

These commands need a lab folder:

- a `nobs docker` command without `--compose`, with or without `--scenario`, except `nobs docker network`;
- a `nobs containerlab` command without a `TOPOLOGY` file;
- `nobs lab ...`, which needs the book lab, not any lab folder (see [Book lab](#book-lab));
- `nobs project ...` (see [Project](#project));
- `nobs device ...`, which needs a lab with containerlab nodes (see [Device](#device));
- `nobs devices` and `nobs environment show`, which work in every lab folder;
- `nobs up`, `nobs status`, `nobs sot ...`, `nobs workshop ...` and the other [commands of an environment](#the-commands-of-an-environment), which need an environment with a `nobs.toml`.

These commands do not need a lab folder. They work from any folder and ignore `--environment` and `NOBS_ENVIRONMENT`: `nobs docker network`, `nobs sonda`, a `nobs docker` command given `--compose FILE`, and a `nobs containerlab` command given a `TOPOLOGY` file. `nobs environment list` does not need a lab folder either, but it uses `--environment` and `NOBS_ENVIRONMENT` when they are set (see [The commands of an environment](#the-commands-of-an-environment)). `nobs tui` and plain `nobs` do the same: they use `--environment` and `NOBS_ENVIRONMENT` when they are set (see [The screen](#the-screen)).

In the lab folder, `nobs docker` uses `docker-compose.yml`, and with `--scenario NAME` it uses `chapters/NAME/docker-compose.yml`. `nobs containerlab` uses `containerlab/lab.yml` in the book lab. In a project, it uses `containerlab/lab.clab.yml`, the file `nobs project render` writes (see [Project](#project)). In a folder with a `nobs.toml` or in another labcli lab, it uses `containerlab/lab.clab.yaml`, else `containerlab/lab.clab.yml`. Docker Compose groups the containers of one stack under a project name. In a folder with a `nobs.toml`, nobs gives Docker Compose the project name from the `project` key of its `[services]` block, when it has one. For the book lab, nobs gives it the project name `netobs`, as netobs does, so every `nobs docker` command in the book lab passes `--project-name netobs`, unless a `nobs.toml` of the book lab sets `project`.

A `nobs.toml` may name other files and names than the defaults. All paths are relative to the folder of the `nobs.toml`. `file` in `[services]` names the compose file, and `project` the project name. `topology` in `[devices]` names the containerlab topology file. In a project folder, the file `nobs project render` writes still comes first. `network` in `[devices]` names the network that `nobs lab deploy` and `nobs lab prepare` create in the book lab; a labcli lab does not use it. Each of these is optional (see [The environment file](#the-environment-file)).

A `nobs.toml` in the book lab folder, next to `chapters/` and `containerlab/lab.yml`, keeps the folder a book lab and overrides its defaults: `topology`, `project` and `network`. The `lab` commands do not use `file` of `[services]`, because each scenario has its own `docker-compose.yml`. Which folder nobs takes is still decided by the walk above, so a `nobs.toml` in a parent folder wins over a book lab lower down.

When nobs finds no lab folder, it prints `nobs: no environment found from here` and exits with 1. When `--environment` or `NOBS_ENVIRONMENT` names a folder that is none of the five kinds, it prints `nobs: no environment at PATH` and exits with 1. When nobs cannot read a `nobs.toml` file it meets on the way, it prints the file and what is wrong (the key, or the line), and exits with 1. In each case nobs runs nothing.

A command that needs a lab folder reads the `.env` file (and the `.setup.env` file, when there is one) of the lab folder. A command that does not need one reads them from the current folder. This is a change from labcli and netobs, which always read the current folder.

## The commands of an environment

An environment is the lab folder a command works on (see [Where nobs runs from](#where-nobs-runs-from)). A folder with a `nobs.toml` describes its environment in that file (see [The environment file](#the-environment-file)). An environment whose `nobs.toml` has a `[workshop]` block can also run the seven `nobs workshop` commands.

A command never takes the name of an environment. It works on the environment of the current folder, or on the one that `--environment` or `NOBS_ENVIRONMENT` names. To work on an environment in another folder, give its folder: `nobs -e /home/me/repo/nobs-t-two status`. A first word that is not a command of nobs is a usage error: nobs prints the error of the command line and exits with 2.

`nobs environment list` lists the environments nobs can find, one per line: the name, the title and the folder, with two spaces between them, sorted by name. An environment whose `nobs.toml` nobs refuses comes after the others: its name is the name of the folder, and in place of the title stands `refused:` and the reason. For now it lists only environments with a `nobs.toml`. nobs looks in these places:

- the environment that holds the current folder;
- the environment that `--environment` or `NOBS_ENVIRONMENT` names;
- each folder directly under the current folder;
- each folder under those folders, so two levels down and no deeper.

| What nobs meets | What it does | Exit code |
|---|---|---|
| no environment | prints nothing | 0 |
| a `nobs.toml` it cannot read, in a folder below the current folder | lists the folder with `refused:` and the reason | 0 |
| a `nobs.toml` it cannot read, upward or in the folder `--environment` or `NOBS_ENVIRONMENT` names | prints the file and what is wrong | 1 |
| `--environment` or `NOBS_ENVIRONMENT` names a folder that is not an environment | prints `nobs: no environment at PATH` | 1 |

For example, from `/home/me/repo`, a folder that holds `labs/nobs-t-two/nobs.toml`:

```
$ nobs environment list
nobs-t-two  Environment two  /home/me/repo/labs/nobs-t-two
```

This is the plain output. On a terminal, `nobs environment list` and `nobs environment show` print their lines in a box (see [Output on a terminal](#output-on-a-terminal)).

`nobs environment show` prints the blocks of the environment of the current folder, one per line, and says what nobs does with each. It works in every lab folder, also with `--environment`. After a setting it read from a `nobs.toml`, nobs writes `read and checked`. In a folder without a `nobs.toml`, these settings are defaults, so nobs writes `default` instead. A version, such as `infrahub 1.11`, is only shown. For example, in an environment with this `nobs.toml`:

```toml
name  = "nobs-t-one"
title = "Environment one"

[sot]
backend = "infrahub"
schema  = "infrahub/schema.yml"

[devices]
network = "env-nobs-t-one"

[services]
project = "nobs-t-one"

[workshop]
workflow_label = "nobs_t_one_quarantine_bgp"
evidence_query = "{device=\"srl1\"}"
silence_hints  = ["Workshop", "workshop"]
```

```
$ nobs environment show
name           nobs-t-one
title          Environment one
folder         /home/me/repo/nobs-t-one
file           nobs.toml
sot            infrahub; schema infrahub/schema.yml
devices        simulated (read and checked; shown only, it does not change how nobs reaches devices); network env-nobs-t-one
observability  metrics prometheus, logs loki, alerts alertmanager (read and checked; addresses come from METRICS_URL, LOGS_URL and ALERTS_URL)
found          interfaces, BGP sessions
services       compose; file docker-compose.yml; project nobs-t-one
actions        read allow, write allow (read and checked; every action follows it)
extras         [workshop] block: nobs workshop rca, evidence, cycle, page, try-it, reset, preflight
```

In a book lab, which has no `nobs.toml`, the output shows the defaults, the topology file and the network that nobs uses:

```
$ nobs environment show
name           book-lab
title          book-lab
folder         /home/me/book-lab
file           none; found as a book lab
sot            file; path containerlab/lab_vars.yml
devices        ssh (default; shown only, it does not change how nobs reaches devices); topology containerlab/lab.yml; network network-observability
observability  metrics prometheus, logs loki, alerts alertmanager (default; addresses come from METRICS_URL, LOGS_URL and ALERTS_URL)
found          metrics not reached
services       compose; file docker-compose.yml
actions        read allow, write allow (default; every action follows it)
extras         none
```

| Row | What it shows |
|---|---|
| `name`, `title` | the name and the title of the environment; without a `nobs.toml`, both are the folder name |
| `folder` | the environment folder |
| `file` | `nobs.toml`, or `none; found as a book lab` (or `a project`, `a compose lab`, `a topology`) when the folder has no `nobs.toml` |
| `sot` | the source of truth: `infrahub` with its `schema` and `load_from` when set, or `file; path <file>`; in a folder without a data file, `none: add containerlab/lab_vars.yml or a nobs.toml with a [sot] block` |
| `devices` | `reach`, then the topology file and the network that nobs uses, when there is one: the ones set in `nobs.toml`, or the ones nobs finds in the folder |
| `observability` | the back-end of the metrics, the logs and the alerts |
| `found` | the kinds of data the metrics have for the devices, for example `interfaces, BGP sessions`; `nothing yet` when the metrics have none; `metrics not reached` when the metrics service does not answer (see [What nobs finds in the metrics](#what-nobs-finds-in-the-metrics)) |
| `services` | `compose` with its file and, when set, its project; or `external` |
| `actions` | the `read` and `write` rules (see [The rule](#the-rule)); without a `write` key, `write` is `deny` when the services are `external` or `nobs.toml` sets `reach = "ssh"`, else `allow` |
| `extras` | `[workshop] block: ...` and the seven commands it allows, or `none` |

In a book lab without a `nobs.toml`, for example, the rows `file` and `sot` are:

```
file           none; found as a book lab
sot            file; path containerlab/lab_vars.yml
```

The commands in the table below are plain commands of nobs. Each one works on the environment of the current folder: the lab folder nobs finds from there, as in [Where nobs runs from](#where-nobs-runs-from), or the folder that `--environment` or `NOBS_ENVIRONMENT` names. nobs reads the `.env` file of that folder first. For example, from `/home/me/repo/nobs-t-one/sub`, `nobs up` starts the environment `nobs-t-one`. From any folder, `nobs -e /home/me/repo/nobs-t-one up` does the same.

For now these commands, except `nobs devices`, need an environment with a `nobs.toml`. `nobs devices` works in every lab folder. The seven `nobs workshop` commands also need its `[workshop]` block; without it they run nothing, print `nobs: workshop <command> needs a [workshop] block in nobs.toml` and exit with 1. In another lab folder, or where nobs finds no lab folder, they run nothing, print `nobs: <command> needs an environment with a nobs.toml` and exit with 1. A book lab with a `nobs.toml` is an environment too. In every book lab, with or without a `nobs.toml`, `up`, `down`, `destroy`, `restart`, `ps`, `logs`, `exec` and `build` print `nobs: <command> does not work in a book lab; use nobs lab deploy and the other nobs lab commands` instead, and exit with 1: the book lab runs with `nobs lab deploy` (see [Book lab](#book-lab)).

Two groups hold some of the commands. `nobs sot` holds the two commands that fill the source of truth: `nobs sot load` and `nobs sot schema [PATH]`. `nobs workshop` holds the seven commands that belong to the workshop itself: `rca`, `evidence`, `cycle`, `page`, `try-it`, `reset` and `preflight`.

There are twenty-five commands. Sixteen of them make no Docker call, and the second column below says so. Each of the others runs `docker compose --project-name <project> -f <folder>/docker-compose.yml`, then the words in the second column. `<project>` is the `project` key of the `[services]` block in the `nobs.toml` of the environment, and `<folder>` is the environment folder. `SERVICES` are service names from the compose file; when you give none, the command acts on all of them.

| Command | What it runs | Notes |
|---|---|---|
| `nobs up [--build] [--no-build] [SERVICES]` | `up -d [--build] [SERVICES]` | starts in the background; creates `.env` when it is missing; prints the seven addresses after it succeeds; `--build` rebuilds the images built from the environment's files; `--no-build` does not, and is the default; when you give both, the last one wins |
| `nobs down` | `down` | removes the containers; the volumes stay |
| `nobs destroy` | `down --volumes --remove-orphans` | removes the containers and the volumes |
| `nobs restart [SERVICES]` | `restart SERVICES`; with no services, `down`, then `build`, then `up -d` | with no services, prints the seven addresses after it succeeds |
| `nobs ps [SERVICES]` | `ps --all [SERVICES]` | lists the containers, stopped ones included |
| `nobs logs [--tail N] [--no-follow] [SERVICE]` | `logs -f --tail=N [SERVICE]` | shows the last 200 lines of each service by default and keeps following them until you press Ctrl-C; `--no-follow` shows the lines and stops, and leaves out `-f` |
| `nobs exec SERVICE [COMMAND]` | `exec [-T] SERVICE COMMAND` | runs `sh` when you give no command; adds `-T` when the input is not a terminal; put words that start with a dash after `--` |
| `nobs build [SERVICES]` | `build [SERVICES]`, then `up -d [SERVICES]` | builds the images, then starts the services |
| `nobs status [OPTIONS]` | no Docker call | asks the seven services if they are up and prints one table; the seven `--…-url` options are in [status](#status) |
| `nobs alerts [OPTIONS]` | no Docker call | lists the active alerts as one table; the options are in [alerts and silences](#alerts-and-silences) |
| `nobs silences [OPTIONS]` | no Docker call | lists the silences as one table; the options are in [alerts and silences](#alerts-and-silences) |
| `nobs sot load [OPTIONS]` | no Docker call | applies the schema file to the source of truth, then loads the lab variables into it; the options are in [sot load, sot schema and maintenance](#sot-load-sot-schema-and-maintenance) |
| `nobs sot schema [PATH] [OPTIONS]` | no Docker call | applies one schema file to the source of truth, by default the `schema` key of `[sot]`; the options are in [sot load, sot schema and maintenance](#sot-load-sot-schema-and-maintenance) |
| `nobs maintenance -d NAME [OPTIONS]` | no Docker call | sets or clears the maintenance flag of a device in the source of truth, then tells Sonda; the options are in [sot load, sot schema and maintenance](#sot-load-sot-schema-and-maintenance) |
| `nobs devices [OPTIONS]` | no Docker call | prints the devices of the environment's source of truth as one table; the options are in [devices](#devices) |
| `nobs workshop rca [DEVICE] [PEER] [OPTIONS]` | no Docker call | prints the most recent root-cause analyses that the AI wrote to the logs; the options are in [workshop rca and workshop evidence](#workshop-rca-and-workshop-evidence) |
| `nobs workshop evidence DEVICE PEER [OPTIONS]` | no Docker call | prints what the source of truth, the metrics and the logs say about one BGP session, then a hint on the policy; the options are in [workshop rca and workshop evidence](#workshop-rca-and-workshop-evidence) |
| `nobs workshop cycle DEVICE PEER [OPTIONS]` | no Docker call | prints four panels about one BGP session: its alert, its silences, the flow runs of the automation and the last decision; with `--trigger` it first starts a new cycle through the webhook; the options are in [workshop cycle and workshop page](#workshop-cycle-and-workshop-page) |
| `nobs workshop page [OPTIONS]` | no Docker call | prints a sample on-call page for a firing alert; the options are in [workshop cycle and workshop page](#workshop-cycle-and-workshop-page) |
| `nobs workshop try-it [OPTIONS]` | no Docker call | runs the four paths of the workshop's alert automation one after another and checks each in the logs; the options are in [workshop try-it](#workshop-try-it) |
| `nobs flap-interface [OPTIONS]` | no Docker call | posts one cascade for an interface and one for each healthy BGP peer on its link to `sonda-server`, so the interface and then BGP go down for a while; the options are in [flap-interface, incident and scenarios](#flap-interface-incident-and-scenarios) |
| `nobs incident [OPTIONS]` | no Docker call | posts one `link-failover` cascade to `sonda-server`: a link flaps, the backup link fills up and its latency grows; the options are in [flap-interface, incident and scenarios](#flap-interface-incident-and-scenarios) |
| `nobs scenarios [OPTIONS]` | no Docker call | lists the scenarios registered with `sonda-server` as one table; the options are in [flap-interface, incident and scenarios](#flap-interface-incident-and-scenarios) |
| `nobs workshop reset [OPTIONS]` | `up sonda-setup`; when a baseline scenario is stuck, `restart sonda-server` and then `up sonda-setup` again; when Loki has no recent log line of `srl1`, `restart sonda-logs` | returns the environment to the state every part of the workshop starts from; it also calls the source of truth, the alerts, Sonda and the logs, and goes on after a step that fails; the options are in [workshop reset](#workshop-reset) |
| `nobs workshop preflight [OPTIONS]` | no Docker call | runs the workshop's own check of the running environment: the data check waits for the metrics and logs and makes events on purpose, the dashboard check asks Grafana for every panel of every dashboard; writes three files; leaves `srl1` in maintenance, so run `nobs workshop reset` after it; the screenshot check is not built; the options are in [workshop preflight](#workshop-preflight) |

The rules in this paragraph hold for every command except `nobs workshop reset`, which goes on after a step that fails; its warnings and exit codes are in [workshop reset](#workshop-reset). When a command makes two calls, nobs stops at the first one that fails. A failed `docker` call makes nobs exit with the code of that call, and `up` and `restart` print no addresses then. When `docker` cannot start, nobs prints `nobs: cannot run docker: <error>` and exits with 1. When the compose file does not exist, nobs prints `nobs: compose file not found: <path>` and exits with 1.

`--verbose` works with every command and makes nobs print more. Without it, nobs leaves out two kinds of lines. The first is the rewrite line of the source of truth (see [sot load, sot schema and maintenance](#sot-load-sot-schema-and-maintenance)). The second is the build log: when `nobs build`, `nobs docker build`, `nobs restart` or `nobs lab rebuild` builds the images, nobs prints `building the images; nobs --verbose shows the build log` and, when the build succeeds, `build done; <n> lines of build log folded`. When the build fails, nobs prints the whole log. `nobs up --build` prints the whole log, because Docker Compose builds and starts in one call there. With `--verbose`, nobs prints both kinds of lines, and the `nobs docker` commands also pass `--verbose` to Docker Compose. `--no-verbose` is the default; when you give both, the last one wins.

`nobs up` creates the `.env` file of the environment from `.env.example` when `.env` is missing, and prints `created <folder>/.env from .env.example`. It never changes a `.env` that exists, and then says nothing. When there is neither a `.env` nor a `.env.example`, it prints `no .env.example in <folder>` and goes on. When the copy fails, it prints `nobs: <folder>/.env: <error>` and exits with 1. `nobs setup` creates the same file, and prints `kept <folder>/.env` when it exists (see [Setup and preflight](#setup-and-preflight)).

Environments often use the same container names and ports, so only one can run at a time. Before `up`, `build` and `restart`, nobs asks Docker for the containers of every other environment it can find, stopped ones included. When there are some, it prints `nobs: containers of the <title> environment are present and share names and ports with this one: <names>; run nobs -e <folder> down first`, exits with 1 and starts nothing. `<title>` and `<folder>` are the title and the folder of that other environment.

After `up`, and after a `restart` with no services, nobs prints the addresses of the seven services.

| Service | Address |
|---|---|
| grafana | `http://localhost:3000` |
| metrics (Prometheus) | `http://localhost:9090` |
| logs (Loki) | `http://localhost:3001` |
| alerts (Alertmanager) | `http://localhost:9093` |
| sot (Infrahub) | `http://localhost:8000` |
| flows (Prefect) | `http://localhost:4200` |
| sonda | `http://localhost:8085` |

Each line is the label of the service and then its address. The label is the kind first and the tool in brackets, or one word for `grafana` and `sonda`. The addresses start in one column, two spaces after the longest label. An address with a login in it, such as `http://me:secret@localhost:3000`, is printed without the login, here and in `nobs status`. The login is also left out when the password holds a `/`, `?` or `#`, but nobs cannot connect with such an address. One case stays visible: a user name that holds a `/`, `?` or `#` and has no password, as in `http://tok/en@host`. When an address has a `:`, also the one before the port, and later an `@` in its path or query, nobs leaves out everything up to the last `@`, because that part could hold a password. For example, `http://host:8080/users/@me` is shown as `http://me`. On a terminal, the lines stand in a box titled `addresses` (see [Output on a terminal](#output-on-a-terminal)). The plain output:

```
grafana                http://localhost:3000
metrics (Prometheus)   http://localhost:9090
logs (Loki)            http://localhost:3001
alerts (Alertmanager)  http://localhost:9093
sot (Infrahub)         http://localhost:8000
flows (Prefect)        http://localhost:4200
sonda                  http://localhost:8085
```

### The environment file

The file `nobs.toml` describes an environment. It is a TOML file in blocks. A block is a line like `[sot]` and the keys under it. Only `[sot]` is required. An example with every block:

```toml
name  = "packt"
title = "Packt"

[sot]
backend = "infrahub"
version = "1.11"
schema  = "infrahub/schema.yml"

[devices]
reach    = "simulated"
topology = "containerlab/lab.clab.yml"
network  = "netobs"

[observability]
metrics = "prometheus"
logs    = "loki"
alerts  = "alertmanager"

[services]
host    = "compose"
file    = "docker-compose.yml"
project = "packt"

[actions]
read  = "allow"
write = "ask"

[workshop]
workflow_label = "packt_quarantine_bgp"
cascade_prefix = "packt-cascade-"
evidence_query = '{device="{device}"}'
silence_hints  = ["Workshop"]
```

The smallest file has only the source of truth:

```toml
[sot]
backend = "file"
path    = "devices.yml"
```

A source of truth is the system that holds what the lab should look like: its devices, their interfaces and BGP sessions, and the maintenance flag of each device. A path is relative to the folder of the `nobs.toml`.

| Key | Type | Default | What it is |
|---|---|---|---|
| `name` | text | the folder name | the name of the environment |
| `title` | text | `name` | the title, used in descriptions and reports |
| `[sot]` `backend` | `"infrahub"` or `"file"` | required | the system that is the source of truth |
| `[sot]` `version` | text | none | the version of that system; shown only |
| `[sot]` `schema` | path | none | the Infrahub schema file of `nobs sot load` and `nobs sot schema`; only for `"infrahub"` |
| `[sot]` `load_from` | path | `lab_vars.yml` | the lab variables file that `nobs sot load` and `nobs workshop reset` load into Infrahub; nobs loads it only into a local address unless you give `--remote` (see [sot load, sot schema and maintenance](#sot-load-sot-schema-and-maintenance)); only for `"infrahub"` |
| `[sot]` `path` | path | required for `"file"` | a file that lists the devices: a `lab_vars.yml` file, a `nobs_project.yml` file or a containerlab topology file; only for `"file"` |
| `[devices]` `reach` | `"simulated"` or `"ssh"` | `"simulated"` | how nobs reaches the devices |
| `[devices]` `topology` | path | the rules of [Where nobs runs from](#where-nobs-runs-from) | the containerlab topology file |
| `[devices]` `network` | text | none | the network of the book lab |
| `[observability]` `metrics` | `"prometheus"`, or a table `{ backend = "prometheus", version = "3" }` | `"prometheus"` | the metrics system |
| `[observability]` `logs` | `"loki"`, or a table with `backend` and `version` | `"loki"` | the logs system |
| `[observability]` `alerts` | `"alertmanager"`, or a table with `backend` and `version` | `"alertmanager"` | the alerts system |
| `[services]` `host` | `"compose"` or `"external"` | `"compose"` | who runs the services: Docker Compose, or someone else |
| `[services]` `file` | path | `docker-compose.yml` | the compose file; only for `"compose"` |
| `[services]` `project` | text | none | the Docker Compose project name; only for `"compose"` |
| `[actions]` `read` | `"allow"`, `"ask"` or `"deny"` | `"allow"` | whether nobs may run actions that only read |
| `[actions]` `write` | `"allow"`, `"ask"` or `"deny"` | `"deny"` when `host` is `"external"` or `reach = "ssh"` is written, else `"allow"` | whether nobs may run actions that change something (see [The rule](#the-rule)) |
| `[workshop]` `evidence_query` | text | required in the block | the Loki query of `nobs workshop evidence` |
| `[workshop]` `silence_hints` | list of texts | required in the block | the words `nobs workshop reset` looks for in silences |
| `[workshop]` `workflow_label` | text | `<name>_quarantine_bgp` | the `workflow` label of the automation in Loki |
| `[workshop]` `cascade_prefix` | text | `<name>-cascade-` | the start of each cascade scenario name |

Today, `backend = "infrahub"` needs the workshop's Infrahub schema, because nobs asks Infrahub for the kinds of that schema. `kubernetes`, NetBox and Nautobot are not values yet.

#### The map of names

The map of names tells nobs which metric names and label names to ask for. A metric is one kind of measured value in Prometheus, such as `interface_oper_state`. A label is a name and value pair on a metric, such as `device="srl1"`. The defaults are the names of the workshop's lab. `[observability.names]` in `nobs.toml` overrides any of them, and a name you leave out keeps its default. An unknown key is an error.

| Key | Default | What it names |
|---|---|---|
| `device` | `"device"` | the label that holds the device name |
| `interface` | `"name"` | the label that holds the interface name |
| `interface_state` | `"interface_oper_state"` | the metric of the oper state of an interface |
| `interface_admin` | `"interface_admin_state"` | the metric of the admin state of an interface |
| `interface_up` | `1` | the value of those metrics that means up |
| `traffic_in` | `"interface_in_octets"` | the metric of the bytes into an interface |
| `traffic_out` | `"interface_out_octets"` | the metric of the bytes out of an interface |
| `alerts` | `"ALERTS"` | the metric of the active alerts |

The BGP names stand in `[observability.names.bgp]`:

| Key | Default | What it names |
|---|---|---|
| `metric` | `"bgp_oper_state"` | the metric of the state of a BGP session |
| `good` | `1` | the value of that metric that means established |
| `peer` | `"peer_address"` | the label that holds the address of the peer |
| `family` | `"afi_safi_name"` | the label that holds the address family |
| `instance` | `"name"` | the label that holds the network instance |
| `admin` | `"bgp_admin_state"` | the metric of the admin state of a session |
| `received_routes` | `"bgp_received_routes"` | the metric of the routes received |
| `sent_routes` | `"bgp_sent_routes"` | the metric of the routes sent |
| `active_routes` | `"bgp_active_routes"` | the metric of the active routes |
| `suppressed_routes` | `"bgp_suppressed_routes"` | the metric of the suppressed routes |

For example, in a lab whose devices carry the label `host`, whose incoming traffic is `if_in_bytes`, and whose BGP metric is `bgp_state` with `6` for established:

```toml
[observability.names]
device     = "host"
traffic_in = "if_in_bytes"

[observability.names.bgp]
metric = "bgp_state"
good   = 6
```

The `[workshop]` block is needed only by the seven `nobs workshop` commands. `flap-interface` and `nobs workshop reset` use `cascade_prefix`; `flap-interface` works without the block and then uses the default, and `flap-interface` uses `title` as the first words of each description (see [flap-interface, incident and scenarios](#flap-interface-incident-and-scenarios)). `nobs workshop reset` uses `silence_hints` to find the silences to expire (see [workshop reset](#workshop-reset)). `nobs workshop cycle` and `nobs workshop try-it` use `workflow_label` as the value of the `workflow` label they look for in Loki (see [workshop cycle and workshop page](#workshop-cycle-and-workshop-page)).

`nobs environment list`, `nobs setup` and the chooser list a `nobs.toml` that nobs cannot read in a folder below, with the reason (see [The commands of an environment](#the-commands-of-an-environment)). When nobs cannot read the `nobs.toml` of the folder it works on, it runs nothing, prints the file and what is wrong, and exits with 1. What is wrong is a key, with its block before a dot, and a reason:

| Reason | When |
|---|---|
| `kind: no longer used; nobs.toml now describes an environment` | the file has the key `kind` of the older form of `nobs.toml` |
| `sot: missing` | there is no `[sot]` block |
| `sot.backend: missing` | `[sot]` has no `backend` |
| `sot.backend: must be "infrahub" or "file", not "netbox"` | `backend` has another value |
| `sot.path: needed when backend is "file"` | a `"file"` source has no `path` |
| `sot.path: only for backend "file"` | an `"infrahub"` source has a `path` |
| `sot.load_from: only for backend "infrahub"`, `sot.schema: only for backend "infrahub"` | a `"file"` source has one of these keys |
| `devices.reach: must be "simulated" or "ssh", not "x"` | `reach` has another value |
| `observability.metrics: must be "prometheus", not "x"` | another metrics system; the same for `logs` (`"loki"`) and `alerts` (`"alertmanager"`) |
| `services.host: must be "compose" or "external", not "kubernetes"` | `host` has another value |
| `services.file: only for host "compose"`, `services.project: only for host "compose"` | an `"external"` host has one of these keys |
| `actions.write: must be "allow", "ask" or "deny", not "x"` | `write` has another value; the same for `read` |
| `workshop.evidence_query: missing`, `workshop.silence_hints: missing` | the `[workshop]` block lacks one of them |
| `devices.colour: unknown key` | a key nobs does not know, with its full dotted path |
| `line 2: <reason>` | the text is not valid TOML |

For example:

```
nobs: /home/me/repo/nobs-t-one/nobs.toml: sot.backend: must be "infrahub" or "file", not "netbox"
```

The `evidence_query` key is a Loki query. It may hold the placeholders `{device}` and `{peer}`. `nobs workshop evidence` replaces each one with the device and the peer you give it, and sends the result to Loki. For example, `evidence_query = "{device=\"{device}\"} != \"license\""` becomes `{device="srl1"} != "license"` for the device `srl1`. The braces around the placeholders belong to the query and stay.

A `"file"` source may have one of three shapes. nobs finds the shape by what the file holds, not by its name, so a topology file named `devices.yml` is read as a topology.

| The file holds | Shape | The devices |
|---|---|---|
| a top-level `topology:` | a containerlab topology | each node under `topology:` `nodes:` is a device, with its name and its `kind`; the site, the role and the BGP sessions are empty, and the file gives no data for the templates of `nobs device render` |
| a top-level `vars:` | a `nobs_project.yml` (see [Project](#project)) | the devices of its `vars:` part, the same ones `nobs project render` writes to `containerlab/lab_vars.yml` |
| a top-level `nodes:` | a `lab_vars.yml` | the devices of its `nodes:` part |

A file with none of these three keys is not a source of truth file, for example a compose file or a topology with the key `topology:` misspelt. A command that reads it prints `nobs: <file>: not a source of truth file; it needs a top-level nodes (lab_vars), vars (nobs_project.yml) or topology (containerlab) key` on standard error and exits with 1.

When the file of `path` does not exist or cannot be read, a command that reads it prints the file and what is wrong, and exits with 1.

With `backend = "file"`, three commands read the file of `path` again on each run. None of them asks for a token or prints the rewrite line (see [sot load, sot schema and maintenance](#sot-load-sot-schema-and-maintenance)), because none of them calls Infrahub.

| Command | With `backend = "file"` |
|---|---|
| `devices` | prints the devices of the file; exit code 0 |
| `maintenance` | prints `nobs: this environment's source of truth is a file, which cannot hold the maintenance flag` on standard error and exits with 1; it sends nothing to Infrahub or Sonda |
| `workshop evidence` | takes the device from the file and names it in its first block, for example `Source of truth (file devices.yml)`; when the file does not hold the device, it prints `Source of truth` and `device not found in the sot (file devices.yml).` as its first block, and ends with the policy hint `decision: stop`; exit code 0 |

The backend changes these three commands, the `sot` and `found` rows of `nobs environment show`, and the devices that the screen shows. `nobs sot load`, `nobs sot schema`, `nobs workshop try-it`, `nobs workshop reset` and `nobs workshop preflight` still talk to Infrahub whatever the backend is. `status` and the `HEALTH` column of the screen still ask Infrahub whether it is up. On the devices workbench, the dim line of the screen shows the backend (see [The five parts of the screen](#the-five-parts-of-the-screen)).

### status

`nobs status` asks each of the seven services whether it is up, one after another, and prints one table. It makes no Docker call. Run it after `nobs up` to see when the stack is ready.

For each service, nobs sends one HTTP GET request (a request that only reads) to the address plus the path in the table below.

| Service | Path | Flag | Variable | Default address |
|---|---|---|---|---|
| Grafana | `/api/health` | `--grafana-url` | none | `http://localhost:3000` |
| Prometheus | `/-/ready` | `--metrics-url` (old: `--prom-url`) | `METRICS_URL` (old: `PROMETHEUS_URL`) | `http://localhost:9090` |
| Loki | `/ready` | `--logs-url` (old: `--loki-url`) | `LOGS_URL` (old: `LOKI_URL`) | `http://localhost:3001` |
| Alertmanager | `/-/ready` | `--alerts-url` (old: `--am-url`, `--alertmanager-url`) | `ALERTS_URL` (old: `ALERTMANAGER_URL`) | `http://localhost:9093` |
| Infrahub | `/health` | `--sot-url` (old: `--infrahub-url`, `--address`) | `INFRAHUB_ADDRESS` | `http://localhost:8000` |
| Prefect | `/api/health` | `--flows-url` (old: `--prefect-url`) | `PREFECT_API_URL` | `http://localhost:4200` |
| Sonda | `/health` | `--sonda-url` | `SONDA_SERVER_URL` | `http://localhost:8085` |

The addresses of the metrics service, the logs service, the alerts service, the source of truth and the flows service have new names. The old names, in brackets in the table, still work, and nobs gives the same result with them. This order holds for each address in the table above, in every command of an environment:

1. the flag;
2. the variable in the shell;
3. the variable in the `.env` file of the environment folder;
4. the variable in the `.setup.env` file of the environment folder;
5. the default address.

nobs takes the first value it finds. The place decides first: a value in an earlier place wins, whatever its name. Inside one place, the new name wins over the old one. For example, `--prom-url` wins over `METRICS_URL` in the shell, `PROMETHEUS_URL` in the shell wins over `METRICS_URL` in `.env`, and `METRICS_URL` in `.env` wins over `PROMETHEUS_URL` in `.env`. An address without a variable, like the one of Grafana in `status`, skips steps 2 to 4. A value that is empty or only spaces is skipped, so an empty shell variable does not hide the value in `.env`. One case differs: when `.env` names an address, with either name and even with an empty value, nobs does not look in `.setup.env` for that address. A trailing `/` on an address is dropped. When the Infrahub address names `infrahub-server`, the name the containers use among themselves, nobs probes `http://localhost:8000` instead.

nobs waits at most 3 seconds for each service. The table has one header line and one line per service, in the order of the table above, with the columns `Service`, `URL` and `State`. The `URL` column shows the address nobs used. `State` shows one of three things:

| State | When |
|---|---|
| `ok` | the service answered with a status code below 400 |
| `http <code>` | the service answered with a status code of 400 or more, for example `http 503` |
| `down (<reason>)` | the service did not answer, for example because nothing listens on the port or the 3 seconds ran out |

The status code is the number at the start of every HTTP reply. `<reason>` is the error text, and it differs between systems. For example, on macOS a port where nothing listens gives `down (io: Connection refused (os error 61))`. When nobs leaves out a part of the address that holds a `/`, `?` or `#`, the reason in the plain output is always `the address cannot be read`. On a terminal, the box shows `down (cannot reach)` for it.

When every service is `ok`, nobs prints nothing more and exits with 0. Otherwise it prints one more line and exits with 1. That line points to `nobs logs`, which shows the logs of the environment. On a terminal, nobs prints the table as a box, and the line says how many services are not up (see [Output on a terminal](#output-on-a-terminal)); the exit codes stay the same. In this example of the plain output, Loki is not ready yet:

```
$ nobs status
Service                URL                    State
grafana                http://localhost:3000  ok
metrics (Prometheus)   http://localhost:9090  ok
logs (Loki)            http://localhost:3001  http 503
alerts (Alertmanager)  http://localhost:9093  ok
sot (Infrahub)         http://localhost:8000  ok
flows (Prefect)        http://localhost:4200  ok
sonda                  http://localhost:8085  ok
Some services are not ready yet: give them a minute, or check nobs logs.
```

### alerts and silences

`nobs alerts` lists the active alerts of Alertmanager as one table. `nobs silences` lists its silences as one table. Each alert carries labels: pairs of a key and a value, like `device=srl1`. A silence is a rule in Alertmanager that mutes the alerts whose labels match it, for a set time. An alert is inhibited when an inhibit rule in Alertmanager mutes it because another, related alert is firing. Neither command makes a Docker call. Each sends one HTTP GET request (a request that only reads) to Alertmanager and waits at most 10 seconds for the answer.

| Command | Flag | What it does |
|---|---|---|
| both | `--alerts-url URL` | gives the address of the alerts service |
| `alerts` | `-l KEY=VALUE`, `--label KEY=VALUE` | shows only the alerts that have this label; repeat it for more labels, and an alert must have them all |
| `alerts` | `--silenced`, `--no-silenced` | shows or leaves out the silenced alerts; they are shown by default |
| `alerts` | `--inhibited`, `--no-inhibited` | shows or leaves out the inhibited alerts; they are shown by default |
| `silences` | `--show-expired` | shows the expired silences too |

When you give both flags of a pair, the last one wins. For the address, nobs looks at `--alerts-url`, then the variable `ALERTS_URL`, then the default address `http://localhost:9093`. The old names `--am-url`, `--alertmanager-url` and `ALERTMANAGER_URL` still work. The full order of the places and the names of an address is in [status](#status).

For `alerts`, nobs asks Alertmanager for the active alerts, and tells it to leave out the silenced or inhibited ones when you give `--no-silenced` or `--no-inhibited`. nobs splits each label at the first `=` and trims spaces around the key and the value. When the same key is given twice, the last value counts. A label without `=` is a mistake: nobs checks every label before it sends anything, and when one is wrong it prints `nobs: --label must be key=value (got '<text>')` and exits with 2.

The table has one header line and one line per alert, in the order Alertmanager sent them. For example, with two alerts:

```
$ nobs alerts
Alertname        Severity  Device / target      State     Age
BgpSessionNotUp  critical  srl1 → 10.0.0.2      firing    20s
InterfaceDown    warning   srl2 → ethernet-1/1  silenced  20s
```

| Column | What it shows |
|---|---|
| `Alertname` | the `alertname` label, or `—` when the alert has none |
| `Severity` | the `severity` label, or `—` when it is missing or empty |
| `Device / target` | the `device` label, or `—` when it is missing. Then an arrow and the target, when the alert has one, as in `srl1 → 10.0.0.2`. The target is the `peer_address` label, or else the `interface` label. An empty label counts as missing. |
| `State` | what the alert is now; see the next table |
| `Age` | the time since the alert started: `42s`, `3m05s`, `2h07m` or `1d3h`; `—` when nobs cannot read the start time |

`State` shows the first row of this table that fits the alert:

| State | When |
|---|---|
| `silenced` | a silence covers the alert |
| `inhibited` | another alert inhibits it |
| `firing` | Alertmanager sent the state `active` |
| the state Alertmanager sent, in lower case | Alertmanager sent another state |
| `—` | Alertmanager sent no state |

When no alert is left to show, nobs prints the header line, then `No alerts match.`, and exits with 0.

`silences` leaves out the expired silences unless you give `--show-expired`. The table has one header line and one line per silence, in the order Alertmanager sent them. For example, with `--show-expired`:

```
$ nobs silences --show-expired
ID             State    Starts (UTC)  Ends (UTC)  Remaining  Matchers                                Creator
0a1b2c3d-4e5…  active   00:50:09      02:50:09    1h00m      alertname=BgpSessionNotUp, device=srl1  alice-the-very
ffffffff-000…  expired  00:50:09      01:49:09    —          device=srl2                             bob
```

| Column | What it shows |
|---|---|
| `ID` | the first 12 characters of the silence id, then `…` |
| `State` | the state Alertmanager sent, for example `active`, `pending` or `expired`, or `?` when it sent none |
| `Starts (UTC)` | the time part `HH:MM:SS` of the start, in UTC; empty when the time is missing |
| `Ends (UTC)` | the time part `HH:MM:SS` of the end, in UTC; empty when the time is missing |
| `Remaining` | the time until the end as `<minutes>m<seconds>s` below one hour, for example `59m0s`, and as `<h>h<mm>m` from one hour up, for example `1h00m`; `—` when the end has passed, and `?` when nobs cannot read the end time |
| `Matchers` | `name=value` for each matcher, joined by `, `; nobs does not show whether a matcher is a regular expression or a "not equal" matcher |
| `Creator` | the first 14 characters of the name of the creator |

When no silence is left to show, nobs prints one line and no table, and exits with 0. `<address>` is the address nobs used:

| When | Line |
|---|---|
| without `--show-expired` | `No silences active or pending in Alertmanager at <address>.` |
| with `--show-expired` | `No silences (any state) in Alertmanager at <address>.` |

| Exit code | When |
|---|---|
| 0 | nobs printed the table, or the line that says there is nothing to show |
| 1 | the alerts service did not answer: `nobs: cannot reach the alerts service at <address>: <error>` |
| 1 | the alerts service answered with a status code of 400 or more: `nobs: the alerts service at <address> answered <status>` |
| 1 | the answer is not a JSON list: `nobs: the alerts service at <address> answered with a body nobs cannot read: <reason>` |
| 2 | a `--label` without `=`, or a flag nobs does not know |

### sot load, sot schema and maintenance

Infrahub is the database where the environment keeps its devices, interfaces and BGP sessions. Each device, interface or BGP session in Infrahub is a node, and each node has a kind, for example `WorkshopDevice`. A schema file tells Infrahub which kinds of node it holds. A lab variables file lists the nodes to put in. Three commands talk to Infrahub, and none makes a Docker call. nobs sends their requests to Infrahub itself, over plain HTTP: an `http://` address, with no encryption.

| Command | What it does |
|---|---|
| `nobs sot load` | applies the schema file, then loads the lab variables file: it creates the nodes that are missing and updates the ones that exist, so you can run it again |
| `nobs sot schema PATH` | applies one schema file |
| `nobs maintenance -d NAME` | sets or clears the `maintenance` flag of one device in Infrahub, then tells Sonda |

| Command | Flag or argument | What it does |
|---|---|---|
| `sot load` | `--schema PATH` | gives the schema file; the default is the `schema` key of the `[sot]` block of `nobs.toml`; without it, nobs prints `nobs: sot.schema: missing in nobs.toml` and exits with 1; with a backend that is not `"infrahub"`, it prints `nobs: sot load needs [sot] backend = "infrahub", or a schema file on the command line` and exits with 1 |
| `sot load` | `--lab-vars PATH` | gives the lab variables file; the default is the `load_from` key of the `[sot]` block of `nobs.toml`, else `lab_vars.yml` |
| `sot load` | `--skip-schema` | does not apply the schema, and does not look for the schema file |
| `sot load`, `sot schema` | `--remote` | loads even when the address of the source of truth is not a local address |
| `sot schema` | `PATH` | gives the schema file; the default is the `schema` key of the `[sot]` block of `nobs.toml`; with a backend that is not `"infrahub"`, nobs needs the path and, without it, prints `nobs: sot schema needs [sot] backend = "infrahub", or a schema file on the command line` and exits with 1 |
| `maintenance` | `-d NAME`, `--device NAME` | gives the name of the device; this flag is required |
| `maintenance` | `--state`, `--clear` | sets the device's `maintenance` flag to true or to false; the last one wins, and `--state` is the default |
| `maintenance` | `--kind KIND` | gives the kind of the node; the default is `WorkshopDevice` |
| all three | `--sot-url URL` | gives the address of the source of truth |
| all three | `--token TOKEN` | gives the token: the secret key that lets nobs use Infrahub |

A relative path is taken from the environment folder, not from the current folder. An absolute path is used as it is.

nobs finds the address and the token in this order: the flag, then the variable, then the default.

| Value | Flag | Variable | Default |
|---|---|---|---|
| the address of the source of truth | `--sot-url URL` | `INFRAHUB_ADDRESS` | `http://localhost:8000` |
| the token | `--token TOKEN` | `INFRAHUB_API_TOKEN` | none |

The old flags `--address` and `--infrahub-url` still work for the address. The full order of the places and the names of an address is in [status](#status). A variable can be set in the shell, in the `.env` file or in the `.setup.env` file of the environment, and nobs looks in that order. A flag or a variable that is empty or only spaces counts as not given. A token you give with `--token` is on the command line of nobs itself, and a list of processes shows it. So keep the token in the `.env` file.

The containers reach Infrahub by the name `infrahub-server`, and your machine cannot. When the address names `infrahub-server`, nobs uses `http://localhost:8000` instead. With `--verbose`, it then prints the rewrite line before any other line: `INFRAHUB_ADDRESS rewritten to host-reachable http://localhost:8000`. Without `--verbose`, the rewrite line is not printed, and the examples below run without `--verbose`. The line says `INFRAHUB_ADDRESS` even when the address came from a flag. A trailing `/` is dropped without a message.

`sot load` and `maintenance` check the token first; `maintenance` does not when the `backend` of `[sot]` is `"file"` (see [The commands of an environment](#the-commands-of-an-environment)). Then `sot load` finds the paths of its files and checks the address of the source of truth.

`sot load` and `sot schema` write into the source of truth, so by default they load only into a local address: one whose host is `localhost`, an address from `127.0.0.0` to `127.255.255.255`, or `::1` (written `[::1]` in an address). This guards against loading lab data into a shared system by mistake. nobs checks the address it would use, after the rewrite of `infrahub-server` to `localhost`. For any other address, nobs sends nothing, prints `nobs: refusing to load into <address>, which is not a local address; give --remote to load anyway` and exits with 1. Give `--remote` when you do mean to load into that address.

After the address check, `sot load` reads the schema file (unless you give `--skip-schema`) and the lab variables file. `sot schema` first checks that its schema file is there, then checks the token, then reads the file. `sot load` and `sot schema` send nothing to Infrahub before they have read their files. When a file is missing, nobs prints `nobs: schema file not found: <path>` or `nobs: lab_vars file not found: <path>`. When a file is there but is not valid YAML, or does not have the shape nobs expects, nobs prints `nobs: cannot read <path>: <reason>`.

`sot load` prints the rewrite line when there is one, then `Applying schema <path>` and `Schema applied` (both left out with `--skip-schema`), then `Loading <path> into Infrahub at <address>`. Infrahub needs a moment before it shows the kinds of a new schema, so nobs waits up to 30 seconds until Infrahub shows `WorkshopDevice`, `WorkshopInterface` and `WorkshopBgpSession`. Then nobs prints one progress line for each device, as soon as it has created or updated that device, for example `device srl1 created` or `device srl1 updated`. After that line, nobs loads the interfaces and BGP sessions of the device, and prints no line for them. Then one table and one last line. For example:

```
$ nobs sot load
Applying schema /home/me/repo/nobs-t-one/infrahub/schema.yml
Schema applied
Loading /home/me/repo/nobs-t-one/lab_vars.yml into Infrahub at http://localhost:8000
device srl1 created
device srl2 created
Node type           Created  Updated  Total
WorkshopDevice      2        0        2
WorkshopInterface   8        0        8
WorkshopBgpSession  6        0        6
Done: 16 nodes across 3 types. Open Infrahub at http://localhost:8000.
```

The table has one line for each kind of node, and `Total` is `Created` plus `Updated`. In the last line, the number is the sum of the `Total` column. Run the command again, and the same nodes show under `Updated` instead of `Created`. When the lab variables file lists no device, nobs also prints `nobs: no devices found in <path>: is --lab-vars the right file?` after the last line, on standard error, the output a program uses for errors and warnings. The exit code stays 0.

A device can also have a device kind: the containerlab kind of the device, for example `nokia_srlinux`. This is not the node kind, such as `WorkshopDevice`. In the lab variables file, it is the optional key `kind` of a device under `nodes:`, for example `srl1: {kind: nokia_srlinux}`. In the schema file, it is the optional attribute `kind` (`kind: Text`) of `WorkshopDevice`. `sot load` writes the device kind of each device that has one. For a device without one, it sends no `kind`, so a schema without the attribute still loads. Removing the key does not clear a kind already in Infrahub. `nobs devices` shows the device kind as it is written; the screen shortens it (see the `KIND` column). nobs does not check it against a list of kinds.

`sot schema` prints the rewrite line when there is one, then `Applying schema <path>` and `Schema applied`.

The `maintenance` flag is a field of each device in Infrahub, `true` or `false`. The `maintenance` command prints the rewrite line when there is one. When Infrahub has no node of that kind with that name, nobs then prints `nobs: <kind> <device> not found in the source of truth.`, exits with 1 and tells Sonda nothing. Otherwise nobs saves the flag and prints `<device>.maintenance: <before> → <after>`, where each value is `false` or `true`. Then it posts one event to Sonda, and Sonda sends it on to Loki. Grafana shows the event on its annotation panel; an annotation is a mark on a graph at the time of an event. The event is a log line with these parts:

| Part | Value |
|---|---|
| label `device` | the name of the device |
| label `source` | `workshop-trigger` when `nobs.toml` has a `[workshop]` block, so the dashboards of the workshop find it; else `environment-trigger` |
| label `event` | `config-push` |
| label `level` | `info` |
| message | `Configured from CLI: <device>.maintenance = True`, or `= False` with `--clear` |

Last, nobs prints one of these lines:

| Flag | Line |
|---|---|
| `--state` | `The next alert for this device will be SKIPPED by the policy.` |
| `--clear` | `The next alert for this device will be evaluated normally.` |

```
$ nobs maintenance -d srl1 --state
srl1.maintenance: false → true
The next alert for this device will be SKIPPED by the policy.
```

| Variable | What it gives | Default |
|---|---|---|
| `SONDA_SERVER_URL` | the address of Sonda | `http://localhost:8085` |
| `SONDA_API_KEY` | the key nobs sends to Sonda | none |
| `SONDA_LOKI_SINK_URL` | the address of Loki as Sonda sees it, where Sonda sends the event | `http://loki:3001` |

These three variables follow the same rule as the Infrahub variables: the shell or the `.env` file, the shell wins, and a value that is empty or only spaces counts as not given. The default address of Sonda here is `http://localhost:8085`, the address of the Sonda that `nobs up` starts; `nobs sonda` uses `http://localhost:8080` by default. nobs waits at most 35 seconds for Sonda.

| Exit code | When |
|---|---|
| 0 | the command finished |
| 1 | `maintenance` with `backend = "file"`: `nobs: this environment's source of truth is a file, which cannot hold the maintenance flag`; nobs asks for no token and sends nothing |
| 1 | there is no token: `nobs: INFRAHUB_API_TOKEN is required (set it in .env or pass --token).` |
| 1 | a file is missing: `nobs: schema file not found: <path>` or `nobs: lab_vars file not found: <path>` |
| 1 | a file cannot be read: `nobs: cannot read <path>: <reason>` |
| 1 | Infrahub did not answer: `nobs: cannot reach <address>: <reason>` |
| 1 | Infrahub answered with a status code other than 200: `nobs: the source of truth answered <status> on <path>: <answer>`, where `<answer>` is the first 200 characters of the answer |
| 1 | Infrahub answered 200 with an error message: `nobs: the source of truth: <message>` |
| 1 | Infrahub has no schema yet, so it does not know the kind of node nobs asks for: `nobs: the source of truth is empty: no schema is loaded yet; run nobs sot load` |
| 1 | Infrahub did not show all three kinds of node in 30 seconds: `nobs: the Infrahub schema kinds nobs needs (<kinds>) are not visible to the source of truth after 30 s`, where `<kinds>` are the ones still missing |
| 1 | `maintenance` found no such node: `nobs: <kind> <device> not found in the source of truth.` |
| 1 | the post to Sonda failed: `nobs: sonda /events post failed: <error>`; the flag stays saved in Infrahub |
| 2 | a flag nobs does not know, a missing `-d`, or a missing `PATH` after `sot schema` |

In the post failure line, `<error>` is `cannot reach <address>: <reason>` when Sonda does not answer, or `sonda answered <status>: <body>` when it answers with a status code of 400 or more.

The files under `captures/` are the record of what the Python SDK (Infrahub's own client library) sent to Infrahub 1.1 and 1.11.2, and what Infrahub answered. The tests of nobs use them.

### devices

`nobs devices` prints the devices of the lab's source of truth (see [The commands of an environment](#the-commands-of-an-environment)) as one table. The command only reads, and it makes no Docker call. It works in every environment: a folder with a `nobs.toml`, the book lab, a project, a labcli lab and a lab with only a topology. A folder without a `nobs.toml` takes its devices from the file of [Where nobs runs from](#where-nobs-runs-from).

| Flag | What it does |
|---|---|
| `--sot-url URL` | gives the address of the source of truth |
| `--token TOKEN` | gives the token for Infrahub |

nobs finds the address and the token in this order: the flag, then the variable, then the default.

| Value | Flag | Variable | Default |
|---|---|---|---|
| the address of the source of truth | `--sot-url URL` | `INFRAHUB_ADDRESS` | `http://localhost:8000` |
| the token | `--token TOKEN` | `INFRAHUB_API_TOKEN` | none |

The full order of the places and the names of an address is in [status](#status). A variable can be set in the shell, in the `.env` file or in the `.setup.env` file of the environment, and nobs looks in that order. A flag or a variable that is empty or only spaces counts as not given. A trailing `/` on an address is dropped. When the address names `infrahub-server`, nobs uses `http://localhost:8000` instead and prints the rewrite line first (see [sot load, sot schema and maintenance](#sot-load-sot-schema-and-maintenance)). Every command that takes the address of the source of truth names its flag `--sot-url`, and accepts the old flags `--infrahub-url` and `--address`.

The table has one header line and one line per device, with the columns lined up:

| Column | What it shows |
|---|---|
| `NAME` | the name of the device |
| `KIND` | the kind of the device, or `—` when the source does not hold one; it comes from the `kind` key of the device in a `lab_vars.yml` file, from the `kind` attribute of the device in Infrahub, or from the node kind of a topology file; when the Infrahub schema has no `kind` attribute, nobs asks again without it, and every device shows `—`; this is not the node kind, such as `WorkshopDevice` (see [sot load, sot schema and maintenance](#sot-load-sot-schema-and-maintenance)) |
| `SITE` | the site of the device, or `—` when the source does not hold one |
| `ROLE` | the role of the device, or `—` when the source does not hold one |
| `MAINT` | `yes` when the maintenance flag of the device is set, else `no` |

For example, with two devices, when the address names `infrahub-server`, with `--verbose`:

```
$ nobs --verbose devices
INFRAHUB_ADDRESS rewritten to host-reachable http://localhost:8000
NAME  KIND  SITE  ROLE  MAINT
srl1  —     lab   edge  no
srl2  —     lab   edge  no
```

After `nobs maintenance -d srl1 --state`, the line of `srl1` ends with `yes`. When the source holds no device, nobs prints the header line alone and exits with 0. In a folder with no file for the source of truth, nobs prints the header line, then `no source of truth file here; add containerlab/lab_vars.yml or a nobs.toml with a [sot] block`, and exits with 0.

With `backend = "file"`, nobs prints the devices of the file, asks for no token and prints no rewrite line (see [The environment file](#the-environment-file)). When that file does not exist or cannot be read, nobs prints `nobs: <file>: <reason>` on standard error and exits with 1. When nobs cannot read the devices from Infrahub, it prints one line on standard error and exits with 1. Standard output then holds nothing, except the rewrite line when one came first.

| Exit code | When |
|---|---|
| 0 | nobs printed the table, or the header line alone |
| 1 | there is no token: `nobs: INFRAHUB_API_TOKEN is required (set it in .env or pass --token).` |
| 1 | Infrahub did not answer: `nobs: cannot reach <address>: <reason>` |
| 1 | Infrahub answered with an error: `nobs: <error>`, where `<error>` is `the source of truth answered <status> on <path>: <answer>` or `the source of truth: <message>` |
| 2 | a flag nobs does not know |

### workshop rca and workshop evidence

Two commands show what the running stack knows about a BGP session. Both only read, and neither makes a Docker call. RCA means root cause analysis. An AI RCA record is a log line in Loki, written by the workshop's automation, that holds a short explanation of why an alert fired. SoT is short for source of truth (see [The commands of an environment](#the-commands-of-an-environment)).

| Command | What it does |
|---|---|
| `nobs workshop rca [DEVICE] [PEER]` | prints the most recent AI RCA records from Loki |
| `nobs workshop evidence DEVICE PEER` | prints what Infrahub, Prometheus and Loki say about one BGP session of one device, then a policy hint |

| Command | Argument or flag | What it does |
|---|---|---|
| `rca` | `DEVICE` | shows only the records of this device; optional |
| `rca` | `PEER` | shows only the records of this peer address; optional; to give a peer without a device, give an empty device: `rca "" 10.1.99.2` |
| `rca` | `--last N` | gives how many of the most recent records to show; the default is 1 |
| `rca` | `--minutes N` | gives how far back to look; the default is 60 |
| `rca` | `--logs-url URL` | gives the address of the logs service |
| `evidence` | `DEVICE`, `PEER` | give the device and the IP address of its peer; both are required |
| `evidence` | `--afi-safi NAME` | gives the address family of the session; the default is `ipv4-unicast` |
| `evidence` | `--instance NAME` | gives the network instance of the session; the default is `default` |
| `evidence` | `--log-minutes N` | gives how many minutes back to look for log lines; the default is 10 |
| `evidence` | `--log-limit N` | gives how many log lines to show at most; the default is 20 |
| `evidence` | `--metrics-url URL`, `--logs-url URL`, `--sot-url URL` | give the addresses of the metrics service, the logs service and the source of truth |
| `evidence` | `--token TOKEN` | gives the token for Infrahub |

nobs finds each address and the token in this order: the flag, then the variable, then the default.

| Value | Flag | Variable | Default |
|---|---|---|---|
| the address of the metrics service (`evidence`) | `--metrics-url URL` | `METRICS_URL` | `http://localhost:9090` |
| the address of the logs service | `--logs-url URL` | `LOGS_URL` | `http://localhost:3001` |
| the address of the source of truth (`evidence`) | `--sot-url URL` | `INFRAHUB_ADDRESS` | `http://localhost:8000` |
| the token for Infrahub (`evidence`) | `--token TOKEN` | `INFRAHUB_API_TOKEN` | none |

The old names still work: `--prom-url` and `PROMETHEUS_URL` for the metrics service, `--loki-url` and `LOKI_URL` for the logs service, and `--infrahub-url` and `--address` for the source of truth. The full order of the places and the names of an address is in [status](#status). A variable can be set in the shell, in the `.env` file or in the `.setup.env` file of the environment, and nobs looks in that order. A flag or a variable that is empty or only spaces counts as not given. A trailing `/` on an address is dropped. Each call waits at most 10 seconds. `evidence` treats the Infrahub address and the token as `nobs sot load` does (see [sot load, sot schema and maintenance](#sot-load-sot-schema-and-maintenance)): when the address names `infrahub-server`, nobs prints the rewrite line first and uses `http://localhost:8000`, and with no token it prints the required-token line and sends nothing. With `backend = "file"`, `evidence` takes the device from the file, asks for no token and does not call Infrahub (see [The commands of an environment](#the-commands-of-an-environment)).

`rca` sends one request to Loki for the lines that carry the labels `source="prefect"` and `ai_rca="true"`, and the labels `device` and `peer_address` when you give them. It asks for the newest lines first, at most `--last` of them. When Loki returns no line, nobs prints one line, where `<scope>` is `device=D peer=P`, `device=D`, `peer=P` or `any device/peer`, and `<folder>` is the workshop folder:

```
No AI RCA records found in the last <minutes>m for <scope>. If you haven't enabled it yet, set ENABLE_AI_RCA=true in <folder>/.env and re-run `nobs up`.
```

Otherwise nobs prints a blank line, then one entry for each line, newest first. A line that is not JSON gives `(skipping unparseable record #<n>)`, where `<n>` is the place of that line in the list, counting from 1. A JSON record gives a first line `<timestamp>  device=<device>  peer=<peer>`, from the record's `timestamp` and its `device` and `peer_address` labels. A missing timestamp leaves that part empty, and a missing label shows as `?`. Then come the record's `message` as plain text and a blank line. nobs removes a leading `AI RCA:` from the message, and the line breaks right after it; a space after it stays. It does not render Markdown. For example:

```
$ nobs workshop rca srl1 10.1.99.2 --last 2

2026-11-06T10:15:48.201Z  device=srl1  peer=10.1.99.2
## Most likely cause
The peer 10.1.99.2 stopped answering.

(skipping unparseable record #2)
```

`evidence` asks Infrahub for the device, asks Prometheus for six numbers one after another, and asks Loki for log lines once. A query to Prometheus or Loki that fails, or that finds nothing, never changes the exit code: the number counts as missing, and the log lines as none. The six numbers are `bgp_admin_state`, `bgp_oper_state`, `bgp_received_routes`, `bgp_sent_routes`, `bgp_active_routes` and `bgp_suppressed_routes`, each with the labels `device`, `peer_address`, `afi_safi_name` and `name` (the instance). The Loki query is the `evidence_query` setting of the workshop with `{device}` and `{peer}` filled in (see [The commands of an environment](#the-commands-of-an-environment)); `--log-minutes` and `--log-limit` set its window and its size.

Then nobs prints a blank line and four blocks, separated by blank lines. Each block is a title line and its body. For example:

```
$ nobs workshop evidence srl1 10.1.99.2

Source of truth (Infrahub)
device          srl1   site=lab  role=edge
maintenance     false
intended peer   yes
expected state  established
reason          ip-mismatch-demo
remote_as       65102

BGP metrics snapshot (Prometheus)
Metric             Value  Decoded
admin_state            1  enable
oper_state             5  active
received_routes        0  —
sent_routes           10  —
active_routes         10  —
suppressed_routes      0  —

logs (Loki) - last 2 relevant line(s)
2026-11-06T10:20:00Z srl1 bgp neighbor 10.1.99.2 session state changed to active
2026-11-06T10:15:48Z srl1 bgp neighbor 10.1.99.2 session state changed to idle

Policy hint
decision: proceed
reason  : SoT expects peer up, but metrics show mismatch
```

The first block names the source of truth in brackets: `Infrahub` with `backend = "infrahub"`, or `file` and the `path` of `[sot]`, as written in `nobs.toml`, with `backend = "file"`, for example `Source of truth (file containerlab/lab_vars.yml)`. Below, `<source>` stands for that name. The first block depends on what the source of truth answered. A peer is intended when the device has a BGP session with that peer address and with the `--afi-safi` family (a session with no family counts as `ipv4-unicast`). The lines `expected state`, `reason` and `remote_as` come from that session, and only when the peer is intended. `expected state` is `—` when the session has none, `reason` is left out when it is missing or empty, and `remote_as` is left out when it is missing or 0. A missing `site` or `role` shows as `?`.

| The source of truth | First block |
|---|---|
| has the device | `Source of truth (<source>)` and the lines of the example |
| has no such device | `Source of truth`, then `device not found in the sot (<source>).` |
| did not answer, answered with an error, or is a file that cannot be read | `Source of truth`, then `sot query failed: <error>`, where `<error>` is `cannot reach <address>: <reason>`, `the source of truth answered <status> on <path>: <answer>`, `the source of truth: <message>` or the file and what is wrong |

In the second block, the `Value` column is right-aligned. A whole number shows without a fraction (`1`, `10`) and any other number as it is (`0.5`). A missing `admin_state` or `oper_state` shows as `-1`, a missing counter as `0`, and a number that is not finite as `?`. `Decoded` is `enable` for an `admin_state` of 1 and `disable` for 2, and `up`, `down`, `idle`, `connect` or `active` for an `oper_state` of 1 to 5. Any other number is `unknown`, a missing state is `—`, and the four counters always show `—`.

The third block is `logs (Loki) - last <n> relevant line(s)` with the lines as Loki holds them, newest first. When there is none, the block is `logs (Loki)` and `No relevant log lines in the window.`

The last block shows the first row of this table that fits:

| decision | reason | When |
|---|---|---|
| `stop` | `device not found in the sot (<source>)`, or the `sot query failed` text | the first block does not hold the device |
| `skip` | `device under maintenance` | the device has `maintenance` set to true |
| `skip` | `peer not intended in SoT` | the peer is not intended |
| `skip` | `SoT expects this peer to be down/disabled` | the expected state, in lower case, is `down` or `disabled`; with no expected state, nobs reads `established` |
| `skip` | `peer matches SoT intent (enabled + up)` | `admin_state` is 1 and `oper_state` is 1 |
| `proceed` | `SoT expects peer up, but metrics show mismatch` | none of the rows above fits |

| Exit code | When |
|---|---|
| 0 | `rca` printed records or the line that says there are none; `evidence` printed its four blocks |
| 1 | `rca` could not get an answer from Loki: `nobs: Failed to query the logs service at <address>: <reason>`. `<reason>` is one of three texts: why nobs could not connect; `the logs service answered <status> on /loki/api/v1/query_range: <answer>`, where `<answer>` is the first 200 characters of the answer; or `the logs service answered with text nobs cannot read: <error>`, where `<error>` says what was wrong with the answer |
| 1 | `evidence` has no token: `nobs: INFRAHUB_API_TOKEN is required (set it in .env or pass --token).` |
| 2 | a flag nobs does not know, a missing `DEVICE` or `PEER` for `evidence`, or a value that is not a whole number of 0 or more for `--last`, `--minutes`, `--log-minutes` or `--log-limit` |

### workshop cycle and workshop page

`cycle` shows one BGP session from the side of the automation that reacts to its alert. `page` shows a firing alert as an on-call page: the short message that wakes the person on duty. Both only read, except `cycle --trigger`, and neither makes a Docker call. Prefect is the tool that runs the automation flows of the workshop, and a flow run is one run of a flow. The webhook is a web address that receives an alert and starts the flow that handles it. An annotation is a pair of a key and a value, like a label, but it holds text for people, such as `summary`.

| Command | What it does |
|---|---|
| `nobs workshop cycle DEVICE PEER` | prints four panels about one BGP session: its alert, its silences, the flow runs of the automation and the last decision |
| `nobs workshop page` | prints a fake on-call page for a firing alert, as if a pager had just gone off |

| Command | Argument or flag | What it does |
|---|---|---|
| `cycle` | `DEVICE`, `PEER` | give the device and the IP address of its peer; both are required |
| `cycle` | `--trigger` | before the panels, sends a new alert to the webhook and waits for the flow run it starts |
| `cycle` | `--status STATUS` | gives the status of the alert that `--trigger` sends, `firing` or `resolved`; the default is `firing`; any other value is a usage error, with or without `--trigger` |
| `cycle` | `--minutes N` | gives how far back the flow runs and the decision are looked for; the default is 30 |
| `cycle` | `--alerts-url URL`, `--logs-url URL`, `--flows-url URL`, `--webhook-url URL` | give the addresses of the alerts service, the logs service, the flows service and the webhook |
| `page` | `-a ALERT`, `--alert ALERT` | shows only an alert with this name; the default is `BgpSessionNotUp`, and an empty name filters nothing |
| `page` | `-d DEVICE`, `--device DEVICE` | shows only an alert on this device; the default is empty, which filters nothing |
| `page` | `-p PEER`, `--peer PEER` | shows only an alert for this peer address; the default is empty, which filters nothing |
| `page` | `--now HH:MM` | gives the time printed after `PAGED`; the default is the current time in UTC |
| `page` | `--alerts-url URL` | gives the address of the alerts service |

nobs finds each address in this order: the flag, then the variable, then the default.

| Value | Flag | Variable | Default |
|---|---|---|---|
| the address of the alerts service | `--alerts-url URL` | `ALERTS_URL` | `http://localhost:9093` |
| the address of the logs service (`cycle`) | `--logs-url URL` | `LOGS_URL` | `http://localhost:3001` |
| the address of the flows service (`cycle`) | `--flows-url URL` | `PREFECT_API_URL` | `http://localhost:4200` |
| the address of the webhook (`cycle`) | `--webhook-url URL` | `WEBHOOK_URL` | `http://localhost:9997/v1/api/webhook` |

The old names still work: `--am-url`, `--alertmanager-url` and `ALERTMANAGER_URL` for the alerts service, `--loki-url` and `LOKI_URL` for the logs service, and `--prefect-url` for the flows service. The full order of the places and the names of an address is in [status](#status). A variable can be set in the shell, in the `.env` file or in the `.setup.env` file of the environment, and nobs looks in that order. A flag or a variable that is empty or only spaces counts as not given. A trailing `/` on the address of Alertmanager, Loki or Prefect is dropped, and so is a trailing `/api` on the address of Prefect, so `http://localhost:4200/api` works as well as `http://localhost:4200`. The address of the webhook is used as it is given. `nobs status` reads `PREFECT_API_URL` too, and drops a trailing `/api` from it as `cycle` does. Each call waits at most 10 seconds, and the post to the webhook waits at most 15.

`cycle` prints a blank line, a title line and a body for each of four panels, in the order of the table below. When a call fails, the panel keeps its title and its body is the error. The exit code stays 0 whatever the panels found. For example, with an alert that a silence mutes, and a flow that started three child flows:

```
$ nobs workshop cycle srl1 10.1.99.2

Alert
BgpSessionNotUp · warning · state=suppressed · age 4m29s
silencedBy: 3f2a9c1e-7b4…

Silences (this peer)
ID             State   Starts    Ends      Remaining
3f2a9c1e-7b4…  active  10:16:00  10:36:00  16m0s

flows (Prefect) - runs of the last 30m
Started   State      Flow
10:15:40  COMPLETED  quarantine_bgp | srl1:10.1.99.2
10:15:41  COMPLETED    ├─ evidence
10:15:44  COMPLETED    ├─ policy
10:15:45  COMPLETED    └─ action

Most recent decision
10:15:48  decision=proceed
reason: SoT expects peer up, but metrics show mismatch

  To drive a fresh cycle (bypassing Alertmanager's repeat_interval):
    nobs workshop cycle srl1 10.1.99.2 --trigger
```

| Panel | What it shows | When nothing is found | When the call fails |
|---|---|---|---|
| `Alert` | the alerts named `BgpSessionNotUp` whose `device` and `peer_address` labels are `DEVICE` and `PEER`, from one call to Alertmanager that includes silenced and inhibited alerts | `No BgpSessionNotUp alert active for <device> → <peer>.` | `alerts query failed: <error>` |
| `Silences (this peer)` | the silences that match `device` equal to `DEVICE` and `peer_address` equal to `PEER`, in every state, the newest start first, at most 5 | `No silences scoped to <device> → <peer>.` | `silences query failed: <error>` |
| `flows (Prefect) - runs of the last <minutes>m` | the flow runs of this device and peer that started within `--minutes`, the newest first, at most 5 runs, each with its child runs | `No quarantine_bgp / resolved_bgp runs for <device>:<peer> in the last <minutes>m.` | `flows query failed: <error>` |
| `Most recent decision` | the newest decision record in Loki for this device and peer within `--minutes` | `No decision audit records for <device> → <peer> in the last <minutes>m.` | `logs query failed: <error>` |

In the last column, `<error>` is the text of the failed call, and `<address>` is the address nobs used, without a trailing `/` (and, for Prefect, without a trailing `/api`). For Alertmanager it is `cannot reach the alerts service at <address>: <reason>`, `the alerts service at <address> answered <status>` or `the alerts service at <address> answered with a body nobs cannot read: <problem>`. For Prefect it is `cannot reach <address>: <reason>`, `the flows service answered <status> on /api/flow_runs/filter: <answer>` or `the flows service answered with text nobs cannot read: <problem>`. For Loki it is `cannot reach <address>: <reason>`, `the logs service answered <status> on /loki/api/v1/query_range: <answer>` or `the logs service answered with text nobs cannot read: <problem>`. `<reason>` is why nobs could not connect, `<answer>` is the first 200 characters of the answer, and `<problem>` says what was wrong with the answer. The `page` fetch error uses the texts of the alerts service.

Each alert in the first panel gives two lines. The first is `BgpSessionNotUp · <severity> · state=<state> · age <age>`. `<severity>` is the `severity` label, or `?` when the alert has none. `<state>` is `firing` when Alertmanager sent the state `active`, `pending` for `unprocessed`, `?` when it sent none, and otherwise the state as it sent it, for example `suppressed`. `<age>` is the time since the alert started, written as in the `alerts` table (`42s`, `3m05s`, `2h07m` or `1d3h`), or `?` when nobs cannot read the start time. The second line is `silencedBy: <id>…` with the first 12 characters of the first silence that mutes the alert, followed by ` (+<n> more)` when `<n>` more silences mute it, or `silencedBy: (none)`.

The silence table has one header line and one line per silence, with these columns:

| Column | What it shows |
|---|---|
| `ID` | the first 12 characters of the silence id, then `…`; `?` when it has none |
| `State` | the state Alertmanager sent, for example `active`, `pending` or `expired`, or `?` when it sent none |
| `Starts` | the time part `HH:MM:SS` of the start, in UTC |
| `Ends` | the time part `HH:MM:SS` of the end, in UTC |
| `Remaining` | the time until the end as in `silences`, for example `16m0s`; `—` when the end has passed, and `?` when nobs cannot read the end time |

For the flow runs, nobs asks Prefect for the 100 newest flow runs and keeps those whose `device` and `peer_address` parameters are `DEVICE` and `PEER`. Some flows start other flows: the run that starts another run is its parent, and the run it starts is a child. Prefect links a child to its parent through a task run, one step inside the parent run. When a selected run has a parent, nobs asks Prefect once for those task runs, and shows each child under its parent as `├─ <name>`, with `└─ <name>` for the last one, the oldest first. The name of a child is cut before the first ` | `. A run whose parent is not among the selected runs gets its own line. A run whose parent is itself a child is not shown. When no selected run has a parent, or when the call for the task runs fails, the list is flat. The columns are `Started` (the time part `HH:MM:SS` of the start, in UTC), `State` (the state type that Prefect sent, for example `COMPLETED`, `RUNNING` or `FAILED`, or `?`) and `Flow` (the name of the run, or `?` when it has none).

For the decision, nobs sends one request to Loki for the newest line that has the labels `source="prefect"`, `workflow` equal to the `workflow_label` key of the `[workshop]` block, `device`, `peer_address` and a `decision` that is not empty. It prints `<time>  decision=<decision>` and `reason: <message>`, where `<time>` is the `HH:MM:SS` part of the `timestamp` of the line, `<decision>` is its `decision` label (`?` when it is missing) and `<message>` is its `message`. When the line is not a JSON object, the body is `Could not parse latest decision JSON.`

Without `--trigger`, nobs ends with the blank line and the two lines of the example above. With `--trigger`, nobs first does this:

| Step | What nobs does |
|---|---|
| 1 | asks Prefect for the flow runs of this device and peer that started in the last 120 minutes, and notes the start of the newest one; when there is none, or the call fails, it notes the current time |
| 2 | sends one alert for `BgpSessionNotUp`, with the status from `--status`, to the webhook; this skips the `repeat_interval` of Alertmanager, the time it waits before it sends the same alert again |
| 3 | prints `posted <status> payload for <device> → <peer>; waiting for new flow run …` |
| 4 | asks Prefect again every 2 seconds, at most 15 times and at most 30 seconds in all, for the flow runs of the last 120 minutes; as soon as an answer holds a run that started after the note, it prints `new flow run started at <HH:MM:SS>`, the start of the newest such run; child runs count too, so this can be the start of a child, a few seconds after the new cycle's first run; when no answer holds one it prints `no new flow run appeared within 30s; rendering current state anyway.`; a call that fails counts as no run |
| 5 | waits 2 more seconds, then prints the four panels, without the last two lines of the example above |

`page` asks Alertmanager once for the alerts. It keeps the alerts in the state `active`, and, for each of `-a`, `-d` and `-p` that is not empty, the alerts whose `alertname`, `device` or `peer_address` label is equal to it. An alert that a silence or an inhibit rule mutes has the state `suppressed`, so once the automation has silenced a peer, `page` does not find its alert. nobs prints the page of the first alert that is left. The folder in the last line is the workshop folder as nobs found it. For example:

```
$ nobs workshop page -d srl1 -p 10.1.99.2 --now 02:14
on-call
PAGED 02:14
BgpSessionNotUp on srl1 — peer 10.1.99.2
BGP peer 10.1.99.2 not reaching Established
firing for: ~4 min
severity: warning

You're awake. The dashboard is your only friend.

  Confirm the alert: nobs alerts
  Open the runbook:  /home/me/repo/nobs-t-one/guides/
```

| Line | What it shows |
|---|---|
| `PAGED <time>` | the time you gave with `--now`, as you gave it; without `--now`, or with an empty one, the current time in UTC as `HH:MM`, because nobs does not know the time zone of the machine |
| the third line | the `alertname` label (`unknown alert` when it is missing), then ` on <device>` when the `device` label is set and not empty, then ` — peer <peer_address>` when the `peer_address` label is set and not empty |
| the fourth line | the `summary` annotation of the alert when it has one; otherwise `BGP peer <peer_address> not reaching Established` for `BgpSessionNotUp`, `interface <interface> flapping above threshold` for `PeerInterfaceFlapping`, and `alert <alertname> firing` for any other alert, where a missing label shows as `?` |
| `firing for: <time>` | the time since the alert started, rounded: `<1 min`, `~<m> min` under an hour, `~<h>h<mm>m` from an hour, and `unknown` when nobs cannot read the start time |
| `severity: <severity>` | the `severity` label, or `unknown` when it is missing |
| the last two lines | the command that lists the alerts, `nobs alerts`, and the `guides/` folder of the workshop |

| Exit code | When |
|---|---|
| 0 | `cycle` printed its panels, whatever they found; `page` printed the page |
| 1 | `cycle --trigger` could not post to the webhook: `nobs: could not POST to webhook: <error>`, where `<error>` is `cannot reach <address>: <reason>` or `the webhook answered <status>: <answer>`, and `<answer>` is the first 200 characters of the answer |
| 1 | `page` could not get the alerts: `nobs: alerts (Alertmanager) fetch failed: <error>` |
| 1 | `page` found no active alert that fits the filters: ``nobs: no firing alert matched the filters. Run `nobs alerts` to see what's currently firing.`` |
| 2 | a flag nobs does not know, a missing `DEVICE` or `PEER` for `cycle`, a `--status` other than `firing` or `resolved`, or a value that is not a whole number of 0 or more for `--minutes` |

### workshop try-it

`try-it` walks the four paths of the alert automation of the workshop, one after another, and proves each path with a query to Loki. The webhook is the web address that receives an alert and starts the flow that handles it. For each path, nobs sends a fake alert to the webhook, then asks Loki until a log line shows what the automation decided. A Loki match is a log line in Loki that fits the query of the path. The maintenance flag is a setting of a device in Infrahub: while it is true, the automation skips the alerts of that device. `try-it` changes the lab: each alert starts real flow runs, and path 2 sets and then clears the maintenance flag of `srl1`. To run it with nobody at the keyboard, for example in CI (an automatic test job), give `--auto`. It makes no Docker call.

The four paths always run in this order. Every path uses the device `srl1`. The panel title of a path is `Path <number> - <title>`. `<workflow_label>` is the `workflow_label` key of the `[workshop]` block of `nobs.toml`, by default `<name>_quarantine_bgp`.

| Path | Title | What nobs sends | The Loki query nobs waits for |
|---|---|---|---|
| 1 | Actionable / mismatch → proceed | a `firing` alert for `srl1` and its peer `10.1.99.2` | `{source="prefect", workflow="<workflow_label>", device="srl1", peer_address="10.1.99.2", decision="proceed"}` |
| 2 | In-maintenance → skip | a `firing` alert for `srl1` and its peer `10.1.99.2`; before it, nobs sets the maintenance flag of `srl1` in Infrahub to true, and after the wait it sets it back to false | `{source="prefect", workflow="<workflow_label>", device="srl1", decision="skip"}` |
| 3 | Healthy peer → skip | a `firing` alert for `srl1` and its peer `10.1.2.2` | `{source="prefect", workflow="<workflow_label>", device="srl1", peer_address="10.1.2.2", decision="skip"}` |
| 4 | Resolved → audit | a `resolved` alert for `srl1` and its peer `10.1.99.2` | `{source="prefect", workflow="<workflow_label>", device="srl1", decision="resolved"}` |

Unlike `nobs maintenance`, `try-it` does not tell Sonda about the flag, so no maintenance event from Sonda reaches Loki.

One run goes through these steps in order. Steps 4 to 9 repeat for each path.

| Step | What nobs does |
|---|---|
| 1 | reads the addresses and the token (see the table below), and stops when there is no token |
| 2 | the pre-flight: prints the panel `Pre-flight`, then asks Prometheus on `/-/ready`, Loki on `/ready`, Alertmanager on `/-/ready` and Infrahub on `/api/healthcheck` (or, when that fails, on `/health`), in this order; each call waits at most 3 seconds; an answer with a status below 400 counts as ready, and so does an answer from Loki with the status 503 whose text holds `Ingester not ready`; it prints `<service> reachable` for each one, where `<service>` is `metrics (Prometheus)`, `logs (Loki)`, `alerts (Alertmanager)` or `sot (Infrahub)`, and stops at the first that is not ready |
| 3 | a pause |
| 4 | prints the panel of the path: a blank line, the title and one or two lines about the path |
| 5 | path 2 only: sets the maintenance flag of `srl1` to true and prints `srl1.maintenance = true` |
| 6 | posts the alert to the webhook and prints `replayed <status> payload for <device> → <peer>` |
| 7 | prints `Waiting for: <label>`, where `<label>` says what the path proves, and waits for the Loki match; on a match it prints `<label> (Loki match count=<n>)` |
| 8 | path 2 only: prints `Clearing srl1 maintenance back to false.`, sets the flag to false and prints `srl1.maintenance = false` |
| 9 | after paths 1 to 3: a pause |
| 10 | prints the panel `Done`, which names the query `{workflow="<workflow_label>"}` to run in Grafana under Explore, Loki |

When the Infrahub address names `infrahub-server`, nobs uses `http://localhost:8000` instead and prints the rewrite line before any other line, as described in [sot load, sot schema and maintenance](#sot-load-sot-schema-and-maintenance).

The wait: nobs asks Loki at once. When the answer has no match, nobs waits 5 seconds and asks again, until a line matches or the time is up. The time is up `--timeout` seconds after the wait started, by the clock, and the time Loki takes to answer counts. When less than 5 seconds are left, nobs waits only the time that is left, then asks one last time. An ask that has started is not cut off, so one wait can last up to 10 seconds longer than `--timeout`. Each ask looks at the last 5 minutes and counts at most 1000 lines. A Loki that does not answer counts as no match. A line that an earlier run wrote in the last 5 minutes also counts as a match, so a run right after another one can match before the automation has done anything new.

The pause: without `--auto`, nobs prints a blank line and `  [Enter to continue, Ctrl-C to bail] ` and waits for Enter. With `--auto`, it prints nothing and waits 2 seconds. When there is no more input to read, for example with `< /dev/null`, nobs exits with 1 and prints nothing more.

Ctrl-C ends nobs at once, at a pause or at any other moment. nobs does not clean up first. If you press Ctrl-C on path 2 after the line `srl1.maintenance = true` and before the line `srl1.maintenance = false`, `srl1` stays in maintenance. To clear the flag, run `nobs maintenance -d srl1 --clear`.

| Flag | Variable | Default | What it does |
|---|---|---|---|
| `--auto` | | off | waits 2 seconds at a pause instead of waiting for Enter |
| `--timeout SECONDS` | | 60 | gives how many seconds nobs waits for the Loki match of each path; a whole number from 0 to 18446744073709551615; with 0 nobs asks Loki once; a number too large for the clock of the machine means nobs waits until Loki matches |
| `--metrics-url URL` | `METRICS_URL` | `http://localhost:9090` | gives the address of the metrics service |
| `--logs-url URL` | `LOGS_URL` | `http://localhost:3001` | gives the address of the logs service |
| `--alerts-url URL` | `ALERTS_URL` | `http://localhost:9093` | gives the address of the alerts service |
| `--sot-url URL` | `INFRAHUB_ADDRESS` | `http://localhost:8000` | gives the address of the source of truth |
| `--webhook-url URL` | `WEBHOOK_URL` | `http://localhost:9997/v1/api/webhook` | gives the address of the webhook |
| `--token TOKEN` | `INFRAHUB_API_TOKEN` | none | gives the token for Infrahub; it is required |

The old names still work: `--prom-url` and `PROMETHEUS_URL` for the metrics service, `--loki-url` and `LOKI_URL` for the logs service, `--am-url`, `--alertmanager-url` and `ALERTMANAGER_URL` for the alerts service, and `--infrahub-url` and `--address` for the source of truth. nobs finds each address and the token in this order: the flag, then the variable, then the default, as in [workshop cycle and workshop page](#workshop-cycle-and-workshop-page). The full order of the places and the names of an address is in [status](#status). A variable can be set in the shell, in the `.env` file or in the `.setup.env` file of the environment, and nobs looks in that order. A flag or a variable that is empty or only spaces counts as not given. A trailing `/` on the address of Prometheus, Loki, Alertmanager or Infrahub is dropped. The address of the webhook is used as it is given. After the pre-flight, each call to Loki or Infrahub waits at most 10 seconds, and the post to the webhook waits at most 15.

nobs prints a blank line before each panel. For example, this is path 2:

```
$ nobs workshop try-it --auto

Path 2 - In-maintenance → skip
Mark srl1 as in maintenance, replay an alert, expect decision='skip'.
srl1.maintenance = true
replayed firing payload for srl1 → 10.1.99.2
Waiting for: quarantine flow saw maintenance=true and skipped
quarantine flow saw maintenance=true and skipped (Loki match count=1)
Clearing srl1 maintenance back to false.
srl1.maintenance = false
```

The lines that start with `nobs:` go to standard error (the channel for error messages), and so does the line `<label> - no Loki match after <timeout>s`, which replaces the match line when a wait times out; `<timeout>` is the value of `--timeout`. Everything else goes to standard output. Two problems do not stop the run, and each prints one line to standard error:

| Line | When |
|---|---|
| `nobs: could not POST to webhook: <error>` | the webhook could not be reached or answered with a status of 400 or more; `<error>` is `cannot reach <address>: <reason>` or `the webhook answered <status>: <answer>`, where `<reason>` is why nobs could not connect and `<answer>` is the first 200 characters of the answer; the run goes on and waits for the Loki match, which most likely times out |
| `nobs: could not find srl1 in the sot (Infrahub) (maintenance toggle skipped)` | Infrahub has no device `srl1`, when nobs sets or clears the flag on path 2; the run goes on |

| Exit code | When |
|---|---|
| 0 | every path found its Loki match |
| 1 | there is no token: `nobs: INFRAHUB_API_TOKEN is required (set it in .env or pass --token).` |
| 1 | a service is not ready in the pre-flight: `nobs: <service> NOT reachable at <url> - bring the stack up first (nobs up)` for `metrics (Prometheus)`, `logs (Loki)` or `alerts (Alertmanager)`, where `<url>` is the address with `/-/ready` or `/ready`, or `nobs: sot (Infrahub) NOT reachable - bring the stack up first (nobs up)`; nobs posts nothing to the webhook |
| 1 | without `--auto`, there is no more input to read at a pause, for example with `< /dev/null`; no message |
| 1 | Infrahub fails with an error other than a missing device, when nobs sets or clears the flag: `nobs: <error>`, where `<error>` is the text of the failed call; the run ends at once, without the `Done` panel; when the clear failed, `srl1` can stay in maintenance, and you clear it as described in the Ctrl-C paragraph |
| 1 | a wait timed out: `nobs: <n> of 4 waits timed out`, printed after the `Done` panel |
| 2 | a flag nobs does not know, or a value for `--timeout` that is not a whole number from 0 to 18446744073709551615, for example `-1` |

### flap-interface, incident and scenarios

`flap-interface` and `incident` make trouble in the lab on purpose, so the dashboards, the alerts and the flows have something to show. `scenarios` lists what is registered. All three talk to the `sonda-server` of the environment, and none of them makes a Docker call. A scenario is a body of JSON that tells Sonda what to make, how fast and for how long. `POST /scenarios` starts it, and the server answers with an ID, a name and a state. A cascade is one scenario body with several signals that follow each other, for example an interface that goes down and a BGP session that goes down after it. `flap-interface` and `incident` change the lab, because they start scenarios. They never stop or delete one: a cascade ends by itself when its duration is over.

To take a real interface of a lab device down, use `nobs device flap` (see [Device](#device)). By default, the simulated flap (`nobs flap-interface`) shows the interface down for 60 seconds at a time, and the SSH flap (`nobs device flap`) takes it down for 5 seconds, once.

On the screen, `F` opens a form for the simulated flap. The form shows 60 seconds and 2 times. When you change nothing in it, the interface is up for 30 seconds, then down for 60 seconds, and does this 2 times, so the flap runs for 3 minutes. The command `nobs flap-interface` runs for 4 minutes by default.

`flap-interface` posts one cascade for an interface and one cascade for each healthy BGP peer on that link (defined below). The interface cascade flaps the interface: it is up for `--up-duration`, then down for `--down-duration`, again and again until `--duration` is over. While the interface is down, its operational state is held at `2` (down). From `--cascade-delay` after it goes down, a log line with the process `UPDOWN` goes to Loki every 2 seconds. A BGP cascade holds the six BGP metrics of one peer at their down values. It is shifted by `--cascade-delay`, so BGP goes down after the interface and comes back with it. The baseline scenarios of the environment have a `while:` clause, a rule that lets a scenario run only while a condition on another signal holds. The clause names these cascades, so the baselines pause while a cascade runs and resume when it finishes.

The name of the interface cascade is `<cascade_prefix><device>-intf-<interface>`, with each `/` of the interface written as `-`. The name of a BGP cascade is `<cascade_prefix><device>-bgp-<peer>`, with each `.` of the address written as `-`. `<cascade_prefix>` is the `cascade_prefix` key of the `[workshop]` block, by default `<name>-cascade-`, and the description of each cascade starts with its `title` setting. For the environment in the example of this page, the names are `nobs-t-one-cascade-srl1-intf-ethernet-1-1` and `nobs-t-one-cascade-srl1-bgp-10-1-2-2`. The device must be `srl1` or `srl2`: `srl1` uses the metric and label names of gNMI collection, and `srl2` those of SNMP. Sonda refuses a cascade whose name is the name of a scenario that is still active, so wait until the first one has finished before you run the command again.

A healthy peer is an intended BGP peer of the device, in `lab_vars.yml` of the environment folder, whose address lies inside the IPv4 network of the interface. That network is the address and the prefix length that `lab_vars.yml` gives the interface. A peer outside that network, for example one set up with a wrong address on purpose, never cascades. When no peer fits, nobs prints a warning and flaps the interface alone. With `--no-cascade`, nobs does not read the file and posts the interface cascade alone.

`incident` posts one cascade named `incident-link-failover-<device>`. The primary interface flaps. Once it is down, the utilization of the backup link rises, and once that is above 70 percent, the latency of the backup link grows. The cascade sends its metrics through Prometheus remote write, not through Telegraf, so the label `source="incident-cascade"` stays on them. `link-failover` is the only kind there is. `incident` does not check the device name: it puts it on the signals as it is.

`scenarios` prints the same table as `nobs sonda list`. When there are no scenarios, it prints the header and then `No scenarios registered.`.

| Flag | Variable | Default | Command | What it does |
|---|---|---|---|---|
| `-d`, `--device DEVICE` | | `srl1` | `flap-interface`, `incident` | gives the device; `flap-interface` accepts `srl1` or `srl2` |
| `-i`, `--interface INTERFACE` | | `ethernet-1/1` | `flap-interface` | gives the interface to flap |
| `--primary-interface INTERFACE` | | `ethernet-1/10` | `incident` | gives the interface that flaps |
| `--backup-interface INTERFACE` | | `ethernet-1/1` | `incident` | gives the interface that takes the load |
| `-k`, `--kind KIND` | | `link-failover` | `incident` | gives the kind of cascade; only `link-failover` is accepted |
| `--duration DURATION` | | `4m` for `flap-interface`, `3m` for `incident` | `flap-interface`, `incident` | gives how long the cascade lives; `incident` turns a bare number such as `90` into `90s` |
| `--up-duration DURATION` | | `30s` | `flap-interface` | gives the time the interface stays up before each down phase |
| `--down-duration DURATION` | | `60s` | `flap-interface` | gives the time the interface stays down in each cycle |
| `--cascade-delay DURATION` | | `10s` | `flap-interface` | gives the wait between the interface going down and BGP going down |
| `--no-cascade` | | off | `flap-interface` | posts the interface cascade only |
| `--sonda-url URL` | `SONDA_SERVER_URL` | `http://localhost:8085` | all three | gives the address of `sonda-server` |
| `--sonda-api-key KEY` | `SONDA_API_KEY` | none | `flap-interface`, `incident` | gives the key to send to `sonda-server`; `scenarios` has no flag for it and uses the variable |
| `--loki-url URL` | `SONDA_LOKI_SINK_URL` | `http://loki:3001` | `flap-interface` | gives the address of Loki that Sonda writes the `UPDOWN` log lines to |
| `--prom-url URL` | `SONDA_PROM_REMOTE_WRITE_URL` | `http://prometheus:9090/api/v1/write` | `incident` | gives the address that Sonda sends the metrics to by Prometheus remote write |
| `--follow` | | off | `flap-interface`, `incident` | keeps polling until the scenarios are done |

nobs finds each address and the key in this order: the flag, then the variable, then the default. A variable can be set in the shell or in the `.env` file of the environment; the shell wins. A flag or a variable that is empty or only spaces counts as not given. A trailing `/` on the address of `sonda-server` is dropped. The default is the port of the Sonda that `up` starts, not the `http://localhost:8080` of `nobs sonda`. The addresses of Loki and Prometheus are the ones Sonda uses from inside the Docker network, so they are not the ones you use from the host. With a key, every call sends it as `Authorization: Bearer <key>`: each post, each poll and `scenarios`. nobs sends each body as `application/json`, and each call waits at most 10 seconds.

A duration is a number with a unit: `500ms`, `30s`, `5m` or `1h`. A bare number counts as seconds. `flap-interface` sends `--duration` as you gave it. It reads `--up-duration`, `--down-duration` and `--cascade-delay` to work out the shift of the BGP cascade: the BGP cascade is up for the up time plus the delay, and down for the down time minus the delay, and never less than 0. When one of them is not a duration and nobs builds a BGP cascade, nobs prints `nobs: <text> is not a duration`, exits with 1 and sends nothing. Without a BGP cascade (with `--no-cascade`, or when no peer fits), nobs does not read them and sends them to Sonda as you gave them.

`flap-interface` goes through these steps in order. It stops at the first one that fails.

| Step | What nobs does |
|---|---|
| 1 | checks that the device is `srl1` or `srl2` |
| 2 | reads `lab_vars.yml` and finds the peers, unless `--no-cascade` is given |
| 3 | builds every body; nothing is printed or sent before all of them are built |
| 4 | prints the warning, when there is no healthy peer and `--no-cascade` is not given |
| 5 | with `--verbose`, prints the line that starts with `Posting` |
| 6 | posts the interface body, then the BGP body of each peer, one after the other |
| 7 | with `--verbose`, prints the table |
| 8 | says what flaps, one line for the interface and one for each peer, then `flap started; ends in about <duration>`; in a terminal these lines are a box with a mark on each line |
| 9 | follows the scenarios, or, with `--verbose`, prints the `registered` line and three hint lines |

`incident` checks the kind, posts its body, prints the table and then the `registered` line and two hint lines, or follows the scenarios. In both examples below, the IDs come from Sonda's answer, and so do the names and the states in the `incident` table; the values here are only an example. This is `flap-interface`:

```
$ nobs flap-interface
srl1 ethernet-1/1 is up for 30s, then down for 60s, in turn until 4m are over, in the simulator
the session to 10.1.2.2 follows
flap started; ends in about 4m
```

With `--verbose`:

```
$ nobs --verbose flap-interface
Posting the flap scenarios for srl1:ethernet-1/1 (peers: 10.1.2.2, duration 4m, cycle 30s up / 60s down) to http://localhost:8085/scenarios
FLAP          SCENARIO_NAME                              ENTRIES
interface     nobs-t-one-cascade-srl1-intf-ethernet-1-1  5a1f0c2e, 7b3d9e41, 9c2e5a60
bgp 10.1.2.2  nobs-t-one-cascade-srl1-bgp-10-1-2-2       1d4f7a90, 2e5a8b01, 3f6b9c12, 4a7cad23, 5b8dbe34, 6c9ecf45, 7daf0056
srl1 ethernet-1/1 is up for 30s, then down for 60s, in turn until 4m are over, in the simulator
the session to 10.1.2.2 follows
flap started; ends in about 4m
registered 10 scenario(s) in 2 flap(s); duration 4m
  The baseline scenarios run again when the flap ends (~4m).
  See them:   nobs sonda list
  Stop early: nobs sonda delete <id>
```

Each cascade pauses a baseline scenario and sends the down values in its place. In the `Posting` line, `peers:` lists the healthy peers that flap with the interface; it says `not flapped` with `--no-cascade`, and `interface only` when no peer fits. The table has one row for each body that nobs posted. `ENTRIES` holds the first 8 characters of the ID of each scenario that Sonda started for that body, or `—` when it started none. The `registered` line counts the scenarios and the flaps (one flap for each body): `registered <n> scenario(s) in <n> flap(s); duration <duration>`. The last two hint lines name the nobs commands that list the scenarios and stop one (see [Sonda](#sonda)); `<id>` is printed as it is, for you to fill in.

And this is `incident`:

```
$ nobs incident --duration 90
Posting the link-failover scenarios for srl1 (ethernet-1/10 → ethernet-1/1, duration 90s) to http://localhost:8085/scenarios
ID                                    NAME                              STATE
5a1f0c2e-3b4d-4e6f-8a9b-0c1d2e3f4a5b  interface_oper_state              running
7b3d9e41-5c6e-4f80-9bac-1d2e3f4a5b6c  incident_backup_link_utilization  running
9c2e5a60-7d8f-4a02-8bce-2e3f4a5b6c7d  incident_latency_ms               running
registered 3 scenario(s): 5a1f0c2e-3b4d-4e6f-8a9b-0c1d2e3f4a5b, 7b3d9e41-5c6e-4f80-9bac-1d2e3f4a5b6c, 9c2e5a60-7d8f-4a02-8bce-2e3f4a5b6c7d
  See them:  nobs sonda list
  Stop:      nobs sonda delete <id>
```

When the answer of Sonda has warnings, `incident` prints each one as `  warning: <warning>` after the table.

With `--follow`, nobs prints no `registered` line and no hint lines. After the table it waits 5 seconds, then asks `sonda-server` for the state of each scenario that is not done yet, with `GET <url>/scenarios/<id>`, and prints `  <first 8 characters of the ID> state=<state>` for each one. It repeats this every 5 seconds. A reply with no state counts as `unknown`. A scenario is done at `finished` or `stopped` for `flap-interface`, and at `finished` for `incident`. For `incident`, `--follow` keeps polling until Ctrl-C when a scenario is stopped or deleted before it finishes. When a poll fails, nobs prints `nobs: poll error on <id>: <error>` and asks again in the next round. When every scenario is done, `flap-interface` prints `all flap scenarios finished or stopped; the baseline scenarios run again`, `incident` prints `all scenarios completed`, and nobs exits with 0. Ctrl-C ends nobs at once. It stops the follow only: the scenarios keep running until their duration is over.

The lines that start with `nobs:` and the lines that start with `  warning:` go to standard error. Everything else goes to standard output.

| Line | When |
|---|---|
| `nobs: unknown device <device>; expected one of srl1, srl2` | `flap-interface` was given another device; nothing is read or sent |
| `nobs: lab_vars file not found: <path>` | `flap-interface` could not find `lab_vars.yml` in the environment folder |
| `nobs: cannot read <path>: <reason>` | `flap-interface` could not read or parse `lab_vars.yml` |
| `nobs: <text> is not a duration` | `flap-interface` was given a time it cannot read, see above |
| `nobs: no healthy BGP peers mapped to <device>:<interface>; running interface flap only.` | a warning: no peer fits the link, and the command goes on with the interface cascade |
| `nobs: unknown kind <kind>; supported: link-failover` | `incident` was given another kind; nothing is sent |
| `nobs: POST <scenario name> failed: <error>` | `flap-interface` could not post a body; the cascades posted before stay |
| `nobs: POST /scenarios failed: <error>` | `incident` could not post its body |
| `nobs: unexpected response shape: <body>` | Sonda answered with a status below 400 but the answer is not a scenario or a list of scenarios, or, for `incident`, a list with none in it; `<body>` is the first 300 characters of the answer |
| `nobs: poll error on <id>: <error>` | a poll of `--follow` failed; nobs tries again in the next round |
| `nobs: cannot reach <url>: <reason>` | `scenarios` could not reach `sonda-server` |
| `nobs: sonda answered <status>: <body>` | `scenarios` got a status of 400 or more |
| `nobs: sonda answered a list nobs cannot read: <reason>` | `scenarios` got an answer that is not a list of scenarios |

In the post and poll lines, `<error>` is `cannot reach <url>: <reason>` or `sonda answered <status>: <body>`, where `<reason>` is why nobs could not connect and `<body>` is the answer as Sonda sent it.

| Exit code | When |
|---|---|
| 0 | the command did what it was asked; with `--follow`, every scenario is done |
| 1 | any `nobs:` line in the table above except the warning and the poll error |
| 2 | a flag nobs does not know |

### workshop reset

`reset` returns the lab to the state every part of the workshop starts from: the two broken BGP peers fire within about a minute, no device is in maintenance, none of the scenarios that step 5 deletes is left in Sonda, no workshop silence is left in Alertmanager, Infrahub holds the two workshop devices, and the log sink of Sonda for `srl1` delivers to Loki. The baseline scenarios are the scenarios that the `sonda-setup` container of the workshop posts to `sonda-server`; they send the normal metrics and log lines of the lab. The log sink is the part of Sonda that sends log lines to Loki. Run `reset` at the start of a session and between parts. You can also run it on a lab that is already clean. It changes the lab: it can load Infrahub, change the `maintenance` flag, expire silences, delete scenarios and restart containers.

`reset` goes through eight steps in this order. When a step fails, `reset` prints a warning and goes on with the next step.

| Step | What nobs does |
|---|---|
| 1 | asks Infrahub for its devices of the kind `WorkshopDevice`; when there are fewer than two, it loads the schema file and the lab variables file (the `load_from` key of `[sot]`, else `lab_vars.yml`) as `nobs sot load` does, and like it refuses an address that is not local unless you give `--remote` |
| 2 | clears the `maintenance` flag of `srl1`, then of `srl2`, and tells Sonda about each one, as `maintenance --clear` does |
| 3 | runs `docker compose` with `up sonda-setup`, and waits until the container has posted the baseline scenarios and exited |
| 4 | expires the active silences of Alertmanager whose comment or creator contains one of the `silence_hints` of the workshop |
| 5 | deletes every Sonda scenario named `cascade_active`, `incident_backup_link_utilization`, `incident_latency_ms` or `updown_logs_down`; `flap-interface` and `incident` start scenarios with these names, and one name can belong to more than one scenario; `reset` does not delete the other scenarios that these two commands start |
| 6 | looks for baseline scenarios that are stuck, and when it finds one, restarts `sonda-server`, waits 5 seconds and runs `sonda-setup` again |
| 7 | unless `--skip-sonda-logs` is given, asks Loki for one log line of `srl1` from the last minute, and restarts `sonda-logs` when there is none |
| 8 | prints the last line, but only when no step printed a warning |

A baseline is stuck when its state is `paused` and the name in the `pending_ref` of its scenario starts with the `cascade_prefix` of the environment or with `incident-link-failover-`. `pending_ref` is the field of a scenario in `sonda-server` that names the scenario it waits for. After step 5, a baseline should run again by itself, and sometimes it does not. In step 7, the question to Loki is `{device="srl1", pipeline="direct"}`. No line in the last minute means that the log sink of Sonda does not deliver, and a restart of `sonda-logs` resets it.

| Flag | Variable | Default | What it does |
|---|---|---|---|
| `--alerts-url URL` | `ALERTS_URL` | `http://localhost:9093` | gives the address of the alerts service |
| `--sonda-url URL` | `SONDA_SERVER_URL` | `http://localhost:8085` | gives the address of `sonda-server` |
| `--logs-url URL` | `LOGS_URL` | `http://localhost:3001` | gives the address of the logs service |
| `--sot-url URL` | `INFRAHUB_ADDRESS` | `http://localhost:8000` | gives the address of the source of truth |
| `--token TOKEN` | `INFRAHUB_API_TOKEN` | none | gives the token for Infrahub |
| `--skip-sonda-logs` | | off | leaves out step 7, so nobs does not ask Loki and does not restart `sonda-logs` |
| `--remote` | | off | lets step 1 load into a source of truth that is not a local address |

The old names still work: `--alertmanager-url`, `--am-url` and `ALERTMANAGER_URL` for the alerts service, `--loki-url` and `LOKI_URL` for the logs service, and `--infrahub-url` and `--address` for the source of truth. nobs finds each address and the token in this order: the flag, then the variable, then the default. The full order of the places and the names of an address is in [status](#status). A variable can be set in the shell, in the `.env` file or in the `.setup.env` file of the environment, and nobs looks in that order. A flag or a variable that is empty or only spaces counts as not given. A trailing `/` on an address is dropped. A token you give with `--token` is on the command line of nobs itself, and a list of processes shows it, so keep the token in the `.env` file. When the address of Infrahub names `infrahub-server`, nobs uses `http://localhost:8000` and prints the rewrite line `INFRAHUB_ADDRESS rewritten to host-reachable http://localhost:8000` after the first line, as `nobs sot load` does.

Two more variables apply. `SONDA_API_KEY` is the key that nobs sends to Sonda as `Authorization: Bearer <key>` in steps 2, 5 and 6; it has no flag and no default. `SONDA_LOKI_SINK_URL` is the address of Loki as Sonda sees it, and its default is `http://loki:3001`; step 2 sends it to Sonda, as `maintenance` does. Each of the two counts as not given when it is empty or only spaces.

Each call to Infrahub, Alertmanager, Sonda and Loki has a time limit:

| Call | Waits at most |
|---|---|
| every call not named below | 10 seconds |
| the message to Sonda in step 2 | 35 seconds |
| the schema load of step 1 | 120 seconds |
| the wait of step 1 until Infrahub shows the three kinds of node | 30 seconds |

The `docker` calls have no time limit. They run with the project name and the compose file of the workshop, like the other commands that call `docker`. nobs does not show the standard output of `docker`, and it shows the standard error. When the compose file is missing, every `docker` call gives a warning, and the steps that need no `docker` go on.

`reset` checks the token first. When there is none, it prints the first line, then the rewrite line when there is one, then the error `nobs: INFRAHUB_API_TOKEN is required (set it in .env or pass --token).`, and exits with 1: it sends nothing, runs no `docker` call and prints no last line.

This is the output for a lab that needed every step. Your lab prints the lines of steps 1 to 7 that apply to it:

```
$ nobs workshop reset
Resetting lab to known-good state.
sot (Infrahub) has 0 WorkshopDevice record(s); re-loading schema + data
  re-loaded Infrahub schema + data (2 device(s) seeded)
  cleared maintenance on: srl1, srl2
  re-applied sonda-server baseline scenarios (idempotent)
  expired 1 workshop-related Alertmanager silence(s)
  deleted 4 lingering cascade scenario(s)
detected 1 wedged baseline(s) after cascade delete; restarting sonda-server
  restarted sonda-server and re-applied baselines
sonda-logs srl1 streams look wedged (no logs (Loki) activity in last 60s); restarting
  restarted sonda-logs (loki sink reset)
lab reset complete — both broken peers should be firing within ~60s
```

Between these lines you also see what `docker compose` writes to standard error during the `docker` calls of steps 3, 6 and 7, for example ` Container sonda-setup Started` and lines that start with `sonda-setup  |`. The example leaves them out. When the address of Infrahub names `infrahub-server`, the rewrite line comes second. On a lab that is already clean, the lines of nobs are the first line, `  sot (Infrahub) already loaded (2 devices)`, the `cleared` line, the `re-applied` line and the last line. In these lines, "wedged" means stuck, "lingering" means left over, "idempotent" means that running it again changes nothing, and `~60s` means about 60 seconds. The lines have these meanings. Everything in the table goes to standard output.

| Line | When |
|---|---|
| `Resetting lab to known-good state.` | always the first line |
| `  sot (Infrahub) already loaded (<n> devices)` | step 1 found two or more devices |
| `sot (Infrahub) has <n> WorkshopDevice record(s); re-loading schema + data` | step 1 found fewer than two; nothing of the load itself is printed |
| `  re-loaded Infrahub schema + data (<n> device(s) seeded)` | the load worked; `<n>` is the number of devices nobs created or updated |
| `  cleared maintenance on: <devices>` | step 2 set the flag to false on at least one device, also when it was already false; `<devices>` are the names, separated by `, ` |
| `  re-applied sonda-server baseline scenarios (idempotent)` | step 3 worked |
| `  expired <n> workshop-related Alertmanager silence(s)` | step 4 expired at least one silence |
| `  deleted <n> lingering cascade scenario(s)` | step 5 deleted at least one scenario |
| `detected <n> wedged baseline(s) after cascade delete; restarting sonda-server` | step 6 found at least one stuck baseline |
| `  restarted sonda-server and re-applied baselines` | the restart and the second `sonda-setup` of step 6 worked |
| `sonda-logs srl1 streams look wedged (no logs (Loki) activity in last 60s); restarting` | step 7 found no log line |
| `  restarted sonda-logs (loki sink reset)` | the restart of step 7 worked |
| `lab reset complete — both broken peers should be firing within ~60s` | the last line, printed only when no warning was printed |

When nobs cannot expire a silence or delete a scenario, it prints nothing and does not count it. The warnings go to standard error. Each one starts with `nobs: `.

| Line | When |
|---|---|
| `nobs: sot (Infrahub) probe failed: <error> — skipping load check` | step 1 could not ask Infrahub, and ends |
| `nobs: sot load failed: <error>` | the load of step 1 failed; `<error>` is the text `nobs sot load` prints after `nobs: `, for example `lab_vars file not found: <path>` |
| `nobs: maintenance --clear failed for <device>: <error>` | step 2 failed for that device; `<error>` is the text `maintenance` prints after `nobs: `, for example `<kind> <device> not found in the source of truth.` or `sonda /events post failed: <error>` |
| `nobs: <call> failed: exited with code <n>` | `docker` ended with a code other than 0; `<call>` is `sonda-setup up`, `sonda-server restart` or `sonda-logs restart`; after a failed `sonda-server restart`, nobs does not run `sonda-setup` again |
| `nobs: <call> failed: cannot run docker: <error>` | `docker` could not start |
| `nobs: compose file not found: <path>` | the compose file is missing; nobs prints this line for each `docker` call it would make |
| `nobs: alerts (Alertmanager) fetch failed: <error> — skipping silence cleanup` | step 4 could not read the silences, and ends |
| `nobs: Sonda /scenarios fetch failed: <error> — skipping cascade cleanup` | step 5 could not read the list of scenarios, and ends |
| `nobs: Sonda /scenarios fetch failed: <error> — skipping wedge check` | step 6 could not read the list of scenarios, and ends |
| `nobs: logs (Loki) probe failed: <error> — skipping sonda-logs check` | step 7 could not ask Loki, and ends |

In these lines, `<error>` is the text of the failed call. For Infrahub it is `cannot reach <url>: <reason>` or `the source of truth answered <status> on <path>: <body>`. For Alertmanager it is `cannot reach the alerts service at <url>: <reason>` or `the alerts service at <url> answered <status>`. For Sonda it is `cannot reach <url>: <reason>`, `sonda answered <status>: <body>` or `sonda answered a list nobs cannot read: <reason>`. For Loki it is `cannot reach <url>: <reason>` or `the logs service answered <status> on <path>: <body>`. `<reason>` is why nobs could not connect, and `<body>` is the answer as the server sent it.

| Exit code | When |
|---|---|
| 0 | nobs printed no warning; the last line is printed |
| 1 | there is no token: `nobs: INFRAHUB_API_TOKEN is required (set it in .env or pass --token).` |
| 1 | nobs printed at least one warning; the last line is not printed |
| 2 | a flag nobs does not know |

### workshop preflight

`preflight` is the workshop's own check of the running environment. Run it before a session, after `nobs up` and `nobs sot load`. It has three checks, and nobs runs the first two. The data check waits until the metrics and the logs hold the series and the log lines the workshop needs, makes events on purpose, and checks that the logs hold them. A series is one metric with one set of label values. The dashboard check asks Grafana for the data of every panel of every dashboard of the workshop. A panel is one chart or table of a dashboard. The screenshot check, a screenshot of every panel, is not built in nobs. `nobs preflight` is a different command: it checks the machine, not the environment (see [Setup and preflight](#setup-and-preflight)).

`preflight` changes the environment, and it leaves `srl1` in maintenance. Its data check starts scenarios in Sonda with `flap-interface` and sets the `maintenance` flag of `srl1` to true, with the same calls as `maintenance`, so Infrahub and Sonda both hear of it. While the flag is true, the policy skips the alerts of `srl1`. Run `nobs workshop reset` after it to clear the flag and to delete the scenarios it left.

`preflight` goes through these steps in order. A failure in steps 2 to 4 ends the run before nobs sends any request. After step 4, only a file that cannot be written ends the run.

| Step | What nobs does |
|---|---|
| 1 | with `--verbose`, prints the rewrite line, when the address of Infrahub names `infrahub-server`, as `reset` does |
| 2 | checks that there is a token |
| 3 | creates the output folder, and its parents, when they are missing |
| 4 | reads every `.json` file in the `grafana/dashboards` folder of the workshop folder |
| 5 | prints an empty line and `Data check — waits for the metrics and logs`, runs the data check and writes `layer_a.json` |
| 6 | prints `Dashboard check — the query of each panel`, runs the dashboard check and writes `layer_b.json` |
| 7 | prints the line about the screenshot check |
| 8 | writes `REPORT.md`, then prints the summary line and the report line |

The data check goes through these steps in order. A wait asks again every 4 seconds, until the answer is right or the time is over. A wait that is not right in time is a failure, and the data check goes on with the next step.

| Step | What nobs does | Waits at most |
|---|---|---|
| 1 | asks Prometheus for `count(bgp_oper_state{pipeline=~".+"})` until it is at least 6 | 180 seconds |
| 2 | asks Prometheus for `count(interface_oper_state{intf_role="peer", pipeline=~".+"})` until it is at least 6 | 180 seconds |
| 3 | asks Loki for the series of `{vendor_facility_process="UPDOWN"}` in the last 5 minutes until the label `pipeline` holds both `direct` and `vector` | 180 seconds |
| 4 | runs `flap-interface --device srl1 --interface ethernet-1/1 --no-cascade --duration 30s --up-duration 3s --down-duration 24s --cascade-delay 10s` and prints its lines as it prints them | no wait |
| 5 | sets the `maintenance` flag of `srl1` to true and tells Sonda, and prints the lines of `maintenance` | no wait |
| 6 | sleeps 130 seconds, so the two-minute windows (`[2m]`) in the queries of the dashboards can fill with the new events, and prints `  ... <n>s left` every 20 seconds | 130 seconds |
| 7 | asks Loki for the lines of `{vendor_facility_process="UPDOWN"}` in the last 5 minutes, at most 200, until there are at least 8 | 30 seconds |
| 8 | asks Loki for the lines of `srl1` with the process `UPDOWN` and a text that matches `Interface .* changed state`, in the last 5 minutes, until there are at least 4 | 30 seconds |
| 9 | asks Loki for `{device="srl1", source="workshop-trigger", event="config-push"}` in the last 5 minutes until there is at least 1 line | 30 seconds |

The data check exits with 1 when a wait failed, or when step 4 or step 5 exited with a code other than 0, and the summary line then says `preflight failures`. Step 4 and step 5 print their own `nobs:` line when they fail, and nobs prints no other line for them.

The dashboard check reads the dashboard files in the order of their names. It takes every panel that is not a `row`, also the panels inside a row, in the order of the file. The targets of a panel are its queries. When the targets of a panel hold `$device` or `${device}`, nobs asks for the panel twice, with the device `srl1` and then with `srl2`. Otherwise it asks once, and prints the device as `(no template)` and uses `srl1` in the query. For each target, nobs sends one `POST /api/ds/query` to Grafana, for the last 5 minutes, and waits at most 15 seconds for the answer. Grafana answers with frames: a frame is one block of data, and a row is one value in its first column. nobs turns each answer into one text. It checks the answer in the order of the table below, and the first row that fits gives the text.

| Answer | When |
|---|---|
| the text of the error, for example `cannot reach <url>: <reason>` | nobs got no answer from Grafana |
| `http <status>` | Grafana answered with a status other than 200 |
| `no results` | the answer has no `results` |
| `ds error: <error>` | the first result has a status of 400 or more, or an `error`; `<error>` is that error, else the status |
| `0 frames` | the first result has no frames |
| `<n> frames, 0 rows` | the frames hold no row; `<n>` is the number of frames that hold values |
| `<n> frames, <m> rows` | the frames hold `<m>` rows; this is the only good answer |

A target is good only when its answer is `<n> frames, <m> rows`. A panel passes when one of its targets is good, fails when none is, and is skipped when it has no target. The dashboard check exits with 1 when a panel failed, and with 0 otherwise.

| Flag | Variable | Default | What it does |
|---|---|---|---|
| `--skip-c` | | off | is accepted and changes nothing, because the screenshot check is not built |
| `--out-dir DIR` | `PREFLIGHT_OUT_DIR` | `/tmp/preflight-out` | gives the folder for the three files |
| `--metrics-url URL` | `METRICS_URL` | `http://localhost:9090` | gives the address of the metrics service |
| `--logs-url URL` | `LOGS_URL` | `http://localhost:3001` | gives the address of the logs service |
| `--grafana-url URL` | `GRAFANA_URL` | `http://localhost:3000` | gives the address of Grafana |
| `--sonda-url URL` | `SONDA_SERVER_URL` | `http://localhost:8085` | gives the address of `sonda-server` |
| `--sot-url URL` | `INFRAHUB_ADDRESS` | `http://localhost:8000` | gives the address of the source of truth |
| `--token TOKEN` | `INFRAHUB_API_TOKEN` | none | gives the token for Infrahub |

The old names still work: `--prom-url` and `PROMETHEUS_URL` for the metrics service, `--loki-url` and `LOKI_URL` for the logs service, and `--infrahub-url` and `--address` for the source of truth. nobs finds each address, the folder and the token in this order: the flag, then the variable, then the default. The full order of the places and the names of an address is in [status](#status). A variable can be set in the shell, in the `.env` file or in the `.setup.env` file of the environment, and nobs looks in that order. A flag or a variable that is empty or only spaces counts as not given. A trailing `/` on an address is dropped. `--with-c` is not accepted: it is a usage error, and nobs exits with 2. A token you give with `--token` is on the command line of nobs itself, and a list of processes shows it, so keep the token in the `.env` file.

Four more variables apply, and none has a flag. `GRAFANA_USER` and `GRAFANA_PASSWORD` are the login that nobs sends to Grafana; both default to `admin`, and nobs never prints them. `SONDA_API_KEY` is the key that step 4 and step 5 of the data check send to Sonda; it has no default. `SONDA_LOKI_SINK_URL` is the address of Loki as Sonda sees it, its default is `http://loki:3001`, and steps 4 and 5 send it to Sonda; it is not the same as `--loki-url`, which is the address nobs itself uses. Each of the four counts as not given when it is empty or only spaces.

`preflight` writes three files into the output folder, and writes over files of the same names. It writes each file as soon as its check is done, so a later failure leaves the earlier files in place.

| File | What it holds |
|---|---|
| `layer_a.json` | a list with one entry for each wait of the data check: `label`, `ok`, `elapsed_s`, `detail` and `expected` |
| `layer_b.json` | a list with one entry for each dashboard: its title, its file and its panels, each with its device, its status and the answer of each target |
| `REPORT.md` | the title and the time (UTC), the exit code of each check, one line for each wait and one table for each dashboard |

This is the output of a run where every check passed. The IDs, the counts and the times come from your environment; the values here are only an example.

```
$ nobs workshop preflight

Data check — waits for the metrics and logs
Data check — wait until the metrics and logs arrive
  [  0.1s] OK   bgp_oper_state pipeline convergence — count = 6
  [  0.1s] OK   interface_oper_state intf_role=peer convergence — count = 6
  [  4.1s] OK   logs pipeline convergence (UPDOWN) — pipelines = direct, vector
Data check — flap an interface, peers not flapped
srl1 ethernet-1/1 is up for 3s, then down for 24s, in turn until 30s are over, in the simulator
flap started; ends in about 30s
Data check — switch the maintenance flag of a device
srl1.maintenance: false → true
The next alert for this device will be SKIPPED by the policy.
Data check — waiting 130s for the 2-minute windows to fill
  ... 130s left
  ... 110s left
  ... 90s left
  ... 70s left
  ... 50s left
  ... 30s left
  ... 10s left
  [  0.1s] OK   logs (Loki) has UPDOWN events from both producers — events last 5m = 12
  [  0.1s] OK   Interface Flap annotation source has lines — flap lines = 8
  [  0.1s] OK   Device Config Push annotation source has lines — config-push lines = 1

Data check — wrote /tmp/preflight-out/layer_a.json
Dashboard check — the query of each panel

=== Workshop One (one.json) — 5 panels ===
  [OK  ] panel #1 timeseries     device=srl1         'BGP sessions'                           → prometheus:1 frames, 3 rows
  [OK  ] panel #1 timeseries     device=srl2         'BGP sessions'                           → prometheus:1 frames, 3 rows
  [OK  ] panel #2 logs           device=(no template) 'Interface events'                       → loki:1 frames, 3 rows
  [OK  ] panel #4 table          device=srl1         'Device record'                          → yesoreyeram-infinity-datasource:1 frames, 3 rows
  [OK  ] panel #4 table          device=srl2         'Device record'                          → yesoreyeram-infinity-datasource:1 frames, 3 rows
  [OK  ] panel #5 stat           device=(no template) 'Lab is up'                              → prometheus:1 frames, 3 rows; prometheus:1 frames, 0 rows
  [SKIP] panel #6 text           device=(no template) 'Notes'                                  → no targets

Dashboard check summary: PASS=6 FAIL=0 SKIP=1
Dashboard check — wrote /tmp/preflight-out/layer_b.json
Screenshot check — not built in nobs, skipped
preflight green (136.8s) — data check exit=0 | dashboard check exit=0 | screenshot check skipped
report: /tmp/preflight-out/REPORT.md
```

The `flap-interface` and `maintenance` lines are the lines of those commands, and their IDs and the first value in the `maintenance` line come from Sonda and Infrahub. A panel line is `[OK  ]`, `[FAIL]` or `[SKIP]`, the panel's ID in the dashboard file, the type of the panel, the device, the title in quotes, an arrow, and the answer of each target as `<type>:<answer>`, joined by `; `. A data source is the service that Grafana reads the data from. `<type>` is the type of that data source, for example `prometheus` or `loki`. `<answer>` is one of the answers in the table above. A panel with no target prints `no targets` after the arrow. nobs cuts the title to 38 characters and the text after the arrow to 140. These are the lines of nobs itself:

| Line | When |
|---|---|
| `Data check — waits for the metrics and logs` | after the empty line, before the data check |
| `Data check — wait until the metrics and logs arrive` | the first line of the data check, before the waits of steps 1 to 3 |
| `  [<s>s] OK   <label> — <detail>` | a wait was right; `<s>` is the seconds it took, with one decimal |
| `  [<s>s] FAIL <label> — <detail>` | a wait was not right in time; `<detail>` is the last answer, else the last error, else `no data` |
| `Data check — flap an interface, peers not flapped` | before step 4; nobs runs `flap-interface` itself, not as a second program |
| `Data check — switch the maintenance flag of a device` | before step 5 |
| `Data check — waiting 130s for the 2-minute windows to fill` | before step 6 |
| `Data check — wrote <path>` | `layer_a.json` is written |
| `Dashboard check — the query of each panel` | the start of the dashboard check |
| `=== <title> (<file>) — <n> panels ===` | after an empty line, at the start of each dashboard; `<title>` is the `title` in the file, else the file name without `.json`; `<n>` counts panels, not lines, so a panel with `$device` gives two lines |
| `Dashboard check summary: PASS=<p> FAIL=<f> SKIP=<s>` | the end of the dashboard check |
| `Dashboard check — wrote <path>` | `layer_b.json` is written |
| `Screenshot check — not built in nobs, skipped` | always, with or without `--skip-c` |
| `preflight green (<s>s) — data check exit=<a> \| dashboard check exit=<b> \| screenshot check skipped` | both exit codes are 0; `<s>` is the seconds since step 4 passed, with one decimal |
| `preflight failures (<s>s) — data check exit=<a> \| dashboard check exit=<b> \| screenshot check skipped` | at least one exit code is not 0 |
| `report: <path>` | the last line, after the summary line |

These lines start with `nobs:` and go to standard error, as do the `nobs:` lines of steps 4 and 5 of the data check. Everything else goes to standard output.

| Line | When |
|---|---|
| `nobs: INFRAHUB_API_TOKEN is required (set it in .env or pass --token).` | there is no token; nothing is sent |
| `nobs: cannot write <path>: <error>` | the folder or a file cannot be written; nobs stops there, so it prints no `wrote` line for that file and no summary |
| `nobs: cannot read <path>: <error>` | the dashboards folder, or a file in it, cannot be read, or the file is not JSON |
| `nobs: no dashboard files in <path>` | the dashboards folder holds no `.json` file |

The whole run takes up to about 13 minutes on an environment that has just started: three waits of up to 180 seconds, 130 seconds of sleep, three waits of up to 30 seconds, and then the dashboard check. On an environment that is ready, the waits are right at once, and the run takes about 130 seconds plus the time of the dashboard check.

| Exit code | When |
|---|---|
| 0 | both checks passed |
| 1 | a wait failed, a panel failed, step 4 or step 5 of the data check failed, or one of the four `nobs:` lines above was printed |
| 2 | a flag nobs does not know, `--with-c` included |

## Setup and preflight

`nobs preflight` checks that this machine can run an environment. It prints one line per check: the name of the check, `ok`, `warn` or `fail`, and a detail. It exits with 1 when any check fails, and with 0 when none does. A `warn` does not change the exit code. `nobs workshop preflight` is a different command: it is the workshop's own check of the running stack (see [workshop preflight](#workshop-preflight)).

A GiB (gibibyte) is 1,073,741,824 bytes, a little more than a GB. nobs compares the exact size with the limits below, and prints the whole GiB, rounded down.

| Check | What nobs looks at | Result |
|---|---|---|
| `docker` | `docker --version` | ok; fail when it cannot run or exits with a non-zero code |
| `compose` | `docker compose version` | same as `docker` |
| `memory` | `sysctl -n hw.memsize` on macOS, `/proc/meminfo` on Linux | ok at 8 GiB or more; warn from 6 GiB to just under 8 GiB; fail under 6 GiB; warn `memory not checked` when nobs cannot read it |
| `disk` | `df -k` of the current folder | ok at 5 GiB free or more; fail under 5 GiB; warn `disk not checked` when nobs cannot read it |
| `network` | a connection (TCP, the way HTTPS starts) to port 443 of five hosts, one after another; nobs waits up to 3 seconds for each connection | ok when all answer; warn when some do not; never fail |

The five hosts are `ghcr.io`, `registry-1.docker.io`, `github.com`, `registry.opsmill.io` and `grafana.com`. For `network`, the detail is `5 hosts answered`, or `no answer from` and the hosts that did not answer. For `docker` and `compose`, the detail is the first line the program printed, or `exited with code <N>`, or the error text when the program cannot start.

For example:

```
$ nobs preflight
docker   ok    Docker version 27.0.1, build 4c2d2b1
compose  ok    Docker Compose version v2.29.1
memory   ok    36 GiB
disk     ok    201 GiB free
network  warn  no answer from registry.opsmill.io
```

Each line is the check name padded to 7 characters, the status padded to 4, and the detail, with two spaces between them. This is the plain output, for scripts. On a terminal, the checks stand in a box titled `this machine`, each with its mark and its status, `✓ ok`, `● warn` or `✗ fail`, in front of its name (see [Output on a terminal](#output-on-a-terminal)).

`nobs setup` prepares one environment. It runs the checks of `nobs preflight` first. When a check fails, it stops with exit 1 and changes nothing. Otherwise it creates the `.env` file of the environment from its `.env.example`, when `.env` is missing. It creates at most one `.env` file.

Which environment depends on where you are:

- When nobs finds an environment from the current folder, or `-e`, `--environment` or `NOBS_ENVIRONMENT` names one, `nobs setup` acts on that one alone. This is any lab folder of [Where nobs runs from](#where-nobs-runs-from), not only one with a `nobs.toml`. It prints one line: `created <folder>/.env from .env.example`, `kept <folder>/.env` or `no .env.example in <folder>`.
- When nobs finds none from here, `nobs setup` creates nothing. It lists the environments that `nobs environment list` finds, one per line: the name, the title and the folder. On a terminal, they stand in the same box as in `nobs environment list`. Its last line says that it created nothing: `no environment here, so no .env was created; run nobs setup -e <folder> to create one`. When it finds no environment at all, that line is `no environment found here or below, so no .env was created`. When nobs refuses every environment it finds, that line is `no environment here that nobs can read, so no .env was created`. It exits with 0 in all cases.

For example, from `/home/me/repo`, which holds `labs/nobs-t-one` and `labs/nobs-t-two`, `nobs setup` prints the checks, then:

```
nobs-t-one  Environment one  /home/me/repo/labs/nobs-t-one
nobs-t-two  Environment two  /home/me/repo/labs/nobs-t-two
no environment here, so no .env was created; run nobs setup -e <folder> to create one
```

`nobs setup -e labs/nobs-t-one`, or `nobs setup` from `/home/me/repo/labs/nobs-t-one`, creates the `.env` file of `nobs-t-one` only.

On a terminal, a failed check looks like this (the colours are left out here). nobs then exits with 1 and creates no `.env`:

```
$ nobs setup
╭─ this machine ──────────────────────────────────╮
│ ✓ ok    docker   Docker version 29.8.2          │
│ ✓ ok    compose  Docker Compose version v2.40.0 │
│ ✓ ok    memory   16 GiB                         │
│ ✗ fail  disk     4 GiB free                     │
│ ● warn  network  no answer from github.com      │
╰─────────────────────────────────────────────────╯
Fix disk, then run nobs setup again.
```

`nobs setup` never changes a `.env` that exists. It stops on a `nobs.toml` it cannot read, upward or in the folder `--environment` names, and then creates no `.env` and exits with 1. A `nobs.toml` that it cannot read in a folder below does not stop it. When `nobs setup` lists the environments, it shows that folder with `refused:` and the reason, as `nobs environment list` does. When the copy fails, nobs prints the problem and exits with 1. `nobs setup` and `nobs preflight` read the `.env` file of the current folder.

## Smoke

`scripts/smoke.sh` runs the smoke check of one or more environments with nobs. A smoke check is a short run that starts a whole stack, tests that its main parts work, and removes the stack again. The script runs the same steps as the `smoke` job, the automated check that runs every day in the repository of the environments of the book's training sessions. It passes only when every step passes on every environment you ask for, the alert wait and `try-it` included. It also has guards that protect stacks already on the machine.

Run it from the nobs repository: `scripts/smoke.sh FOLDER [FOLDER ...]`. Each `FOLDER` is the folder of one environment. A `FOLDER` that is not an absolute path counts from the folder you run the script in. The script checks the environments one after another, in the order you give them. For example:

```
$ scripts/smoke.sh ../labs/autocon5 ../labs/packt
```

The script takes the program from `NOBS`, which is `nobs` on the path unless you set it. A `NOBS` that holds a slash but does not start with one also counts from the folder you run the script in.

Each environment folder needs a `nobs.toml` with a line `project = "..."` at the start of the line, with one space on both sides of `=` and the value in double quotes. The `project` is the compose project of the stack. A compose project is the group of containers, networks and volumes that Docker Compose makes for one stack. The script runs every nobs command from the environment folder, so nobs finds the environment there: `nobs setup`, `nobs up`, and so on. When the environment folder does not exist, the script treats the `project` as missing and refuses the environment.

The script also reads the fixed container names and the fixed network names of the stack from the `docker-compose.yml` in the environment folder. It takes the value of every `container_name:` line, with or without quotes around it. For the networks, it takes the value of every `name:` line inside the top-level `networks:` block, which starts at the line `networks:` with no indent and ends at the next line that starts with a character other than a space, a tab or `#`, so a blank line or a comment line does not end it; a `networks:` key inside a service is not read. A line that starts with `#` is not a name. An environment folder without that file has no fixed names.

For each environment, the script runs these steps in order. The first step that fails stops the steps. A failed environment does not stop the next one.

| Step | What the script does | Limit |
|---|---|---|
| `setup` | runs `nobs setup`, which checks the machine first and then creates `.env` | none of its own |
| `up` | runs `nobs up` | none of its own |
| three readiness waits | asks `http://localhost:9090/-/ready`, then `http://localhost:3001/ready`, then `http://localhost:9093/-/ready` with `curl`, and passes when the address answers with a status below 400 | up to 60 tries, `SMOKE_SLEEP` seconds apart, then one last check; each `curl` waits up to 3 seconds |
| the Infrahub HTTP listener | asks `http://localhost:8000/health`, and when that fails `http://localhost:8000/api/healthcheck`; passes when either answers with a status below 400 | the same tries |
| the Infrahub schema write | sends a POST to `http://localhost:8000/api/schema/load?branch=main` with the environment's token and a body that holds only the schema version; passes on HTTP 200 | up to 60 tries, `SMOKE_SLEEP` seconds apart; each `curl` waits up to 5 seconds |
| `sot load` | runs `nobs sot load` | none of its own |
| the alert wait | runs `nobs alerts -l alertname=<alert>` and passes when at least one line of the answer holds the word `firing`; `<alert>` is `SMOKE_ALERT` | up to 24 tries, `SMOKE_SLEEP` seconds apart; with the default of 5 seconds that is 120 seconds |
| `workshop try-it --auto` | runs `nobs workshop try-it --auto` | none of its own |
| the logs, after a failed step only | runs `nobs logs --no-follow --tail 100 <service>` for `prefect-flows`, `webhook`, `alertmanager`, `prometheus`, `loki` and `infrahub-server`, one after another | none of its own |
| `destroy` | runs `nobs destroy`, always, once the guards have passed; when it fails, the environment fails | none of its own |

An environment that runs for more than 25 minutes (1500 seconds) also counts as failed. The script checks this when the environment ends. It does not stop an environment that runs long.

Before an environment starts, the script runs its guards. A guard is a check that must pass before the script does anything. The script checks the cases below in this order, stops at the first one that fails, and refuses the environment:

- the `nobs.toml` has no `project` line;
- containers, volumes or networks of its compose project already exist (the script lists them with `docker ps -a`, `docker volume ls` and `docker network ls`, filtered by the label `com.docker.compose.project=<project>`, a tag that Docker Compose puts on everything it makes for a project);
- a container has one of the fixed names of the compose file, whatever its project (the script lists all containers with `docker ps -a` and compares the names exactly, so `webhook2` is not `webhook`);
- a Docker network has one of the fixed network names of the compose file, whatever its project (the script lists all networks with `docker network ls` and compares the names exactly);
- one of the host ports in `SMOKE_PORTS` is in use (a connection to `127.0.0.1` on that port works);
- a `docker` listing fails (the script checks this each time it runs a listing, so it can stop at any `docker` case above).

The two name guards look at every container and network on the machine, not only at those of the project. A fixed name does not depend on the project, so a container or a network of another stack can already have it. Two containers cannot have the same name, so the stack would fail after it had created some of its other parts. The script does not start next to a network with a fixed name either, because it cannot tell whether the stack would fail on it or use it. A network without a fixed name is checked only by the project guard, through the project label.

Only when all the guards pass does the script set up its clean-up: the `destroy` that runs when the environment ends or the script is stopped. The reason is that `destroy` runs `down --volumes --remove-orphans`, which removes the containers, the networks and the volumes of the project. Without the guards, the script could delete a stack, and its data, that it did not create. A refused environment touches nothing, runs no nobs command, and counts as failed.

The script has four settings, all environment variables, and no others:

| Variable | Default | Meaning |
|---|---|---|
| `NOBS` | `nobs` | the nobs program to run |
| `SMOKE_PORTS` | `8085 9005 9006 8686 3001 9090 9093 3000 8000 9997 4200` | the host ports the guards check, separated by spaces |
| `SMOKE_SLEEP` | `5` | seconds between two tries of a wait |
| `SMOKE_ALERT` | `BgpSessionNotUp` | the `alertname` the alert wait looks for |

The schema write needs a token. The script reads it from the line of the environment's `.env` file that starts with `INFRAHUB_API_TOKEN=`, with no space and no `export`. When more than one line has the key, the last line wins. A pair of double quotes or single quotes around the value is removed. The script puts the token only in the header of the schema-write request, as part of the `curl` command line. It does not pass the token to `nobs` or `docker`, and does not print it. `nobs` reads the token from the same `.env` file by itself. A token you exported in your shell reaches every program the script runs, because the script does not remove it.

The table below lists every line the script prints itself. `<folder>` is the environment folder as you gave it. The output of the programs it runs (nobs and Docker) appears as they print it. The `alerts` table is read by the script and not shown.

| Line | When it appears |
|---|---|
| `smoke: usage: scripts/smoke.sh FOLDER [FOLDER ...]` | you gave no `FOLDER`; the script exits with 2 |
| `smoke: <folder>: no project in nobs.toml; refusing to start` | the `project` line is missing, or the environment folder or its `nobs.toml` cannot be read |
| `smoke: <folder>: docker <listing> failed (exit <code>); refusing to start` | a `docker` listing exits with a non-zero code; `<listing>` is `ps`, `volume ls` or `network ls` |
| `smoke: <folder>: <things> of project <project> exist (<list>); refusing to start` | the compose project already has parts; `<things>` is `containers`, `volumes` or `networks`, and `<list>` holds their names, separated by `, ` |
| `smoke: <folder>: containers named by the compose file exist (<names>); refusing to start` | a container has one of the fixed names of the compose file, whatever its project; `<names>` holds the fixed names that exist, separated by `, ` |
| `smoke: <folder>: network <networks> exists; refusing to start` | a Docker network has one of the fixed network names of the compose file, whatever its project; `<networks>` holds the fixed names that exist, separated by `, ` |
| `smoke: <folder>: ports in use (<ports>); refusing to start` | one or more ports of `SMOKE_PORTS` are in use; `<ports>` holds them, separated by `, ` |
| `smoke: <folder>: <command>` | before each nobs command; `<command>` is `setup`, `up`, `sot load`, `workshop try-it --auto` or `destroy` |
| `smoke: <folder>: <command> failed (exit <code>)` | that nobs command exited with a non-zero code |
| `smoke: <folder>: wait <url>` | before a readiness wait |
| `smoke: <folder>: <url> is ready` | the address answered with a status below 400 |
| `smoke: <folder>: <url> never ready` | the address did not answer with a status below 400 in time |
| `smoke: <folder>: wait Infrahub HTTP listener` | before the listener wait |
| `smoke: <folder>: Infrahub listener is up` | the listener answered with a status below 400 |
| `smoke: <folder>: Infrahub HTTP listener never came up` | the listener did not answer with a status below 400 in time |
| `smoke: <folder>: wait Infrahub schema writes` | before the schema-write wait |
| `smoke: <folder>: Infrahub schema-write path is ready` | the schema write returned HTTP 200 |
| `smoke: <folder>: Infrahub never ready for schema writes (last code: <code>)` | no try returned HTTP 200; `<code>` is the HTTP code of the last try, or `000000` when `curl` could not connect or timed out |
| `smoke: <folder>: wait <alert> alert` | before the alert wait |
| `smoke: <folder>: <alert> is firing (<count> alert(s))` | the alert wait passed; `<count>` is the number of lines with `firing` |
| `smoke: <folder>: alerts failed (exit <code>)` | the alert wait timed out and the last `alerts` call exited with a non-zero code; printed just before the line below |
| `smoke: <folder>: no firing <alert> alert after 120s` | the alert wait timed out; the text says 120s even when `SMOKE_SLEEP` is not 5 |
| `smoke: <folder>: logs` | a step failed, before the logs |
| `===== <service> =====` | before the logs of each of the six services |
| `smoke: <folder>: over the 25-minute limit` | the environment took more than 1500 seconds |
| `smoke: <folder>: ok in <seconds>s` | the environment passed |
| `smoke: <folder>: failed in <seconds>s` | the environment failed or was refused |
| `smoke: <passed> of <total> environments ok` | the last line, after all environments |

After the guards of an environment pass, Ctrl-C or a TERM signal makes the script run `destroy` for that environment and then end with exit 1. It prints no `failed in` line and no last line, and it does not check the next environments. Ctrl-C also reaches the program the script is running, so that program stops first. A TERM signal reaches only the script, so the script waits until the running program ends; during `up` or `try-it`, that can take minutes. A signal during `destroy` does not start `destroy` a second time. Ctrl-C during `destroy` stops `destroy`, and the stack can stay on the machine; then run `nobs destroy` yourself in the environment folder. During the guards or between two environments, the script ends at once with no `destroy`: the shell shows exit code 130 after Ctrl-C and 143 after TERM.

| Exit code | Meaning |
|---|---|
| 0 | every environment is ok |
| 1 | an environment failed or was refused, or the script got Ctrl-C or a TERM signal after the guards of an environment passed |
| 2 | no `FOLDER` was given |
| 130 or 143 | Ctrl-C (130) or a TERM signal (143) during the guards or between two environments |

For example, `scripts/smoke.sh autocon5 packt`, run from the folder that holds both, where both environments pass. The `...` marks the lines left out, and the seconds are examples:

```
...
smoke: autocon5: ok in 198s
...
smoke: packt: destroy
...
smoke: packt: ok in 146s
smoke: 2 of 2 environments ok
```

And the last lines of a run where `packt` fails at the alert wait. The `...` marks the output of nobs and Docker, and the logs of the four other services are left out:

```
smoke: packt: wait BgpSessionNotUp alert
smoke: packt: no firing BgpSessionNotUp alert after 120s
smoke: packt: logs
===== prefect-flows =====
...
===== infrahub-server =====
...
smoke: packt: destroy
...
smoke: packt: failed in 655s
smoke: 1 of 2 environments ok
```

## Book lab

The book lab is the lab of the book "Modern Network Observability". Seven `nobs lab` commands work on it. `deploy` brings it up, `destroy` takes it down, `purge` takes the whole lab down whatever chapter runs, and `show` lists what runs. `prepare` starts over: it takes the whole lab down and brings one scenario up. `update` and `rebuild` work on the services of a scenario, where a service is one container that the compose file of the scenario describes. Use `update` after you change the config files of a service, and `rebuild` after you change its Dockerfile, the file that says how to build its image. The seven commands replace the netobs commands with the same names.

The lab has two parts. The first part is a containerlab topology, the file `containerlab/lab.yml`. A topology lists the network devices of the lab and how they connect. Each device is a node, and each node runs as one container. The second part is one Docker Compose stack for each chapter, in `chapters/<scenario>/docker-compose.yml`. A scenario is a folder under `chapters/` that holds a `docker-compose.yml` file. nobs lists the scenarios from the folder, so a new chapter folder is a new scenario. A stack is the set of containers that one compose file starts. Docker Compose groups the containers of one stack under a project name, and by default nobs gives every scenario the project name `netobs`. Every chapter's stack joins one Docker network that the whole lab shares, `network-observability` by default. How nobs knows that a folder is the book lab is in [Where nobs runs from](#where-nobs-runs-from).

Run the commands inside the Linux machine `clab`, with the Linux binary, in the way the `containerlab` commands run (see [Commands](#commands)). For example: `orb -m clab <path> lab deploy -s ch1`, where `<path>` is the full path of `target/aarch64-unknown-linux-musl/release/nobs`. nobs runs containerlab without `sudo` unless you give `--sudo` or set `LAB_SUDO` to true. This differs from `nobs containerlab`, which runs with `sudo` unless you give `--no-sudo`. With `--sudo`, nobs tells sudo to keep the `${NAME}` variables of the topology file, as `nobs containerlab` does.

Each command runs its steps one after another. nobs builds the path of each file from the path of the lab folder. When nobs finds the lab folder itself, this is a full path; when you give `--environment` or `NOBS_ENVIRONMENT` as a relative path, it is relative too. In the lists below, `<topology>` is that path of the topology file, and the compose file is shown from the lab folder to keep the lines short.

`nobs lab deploy -s <scenario>` runs these steps:

1. It checks for clashes (see [The clash check](#the-clash-check)).
2. It checks that Docker has the image of each node. The topology names that image on the node, on the node's kind or in its defaults (see [The image check](#the-image-check)).
3. It lists the Docker networks. When a network with that name exists, nobs uses it as it is. nobs does not check its subnet. An earlier run or another tool may have made it, and that is not a clash. Otherwise nobs creates a bridge network with the subnet.
4. It runs `containerlab deploy -t <topology>`.
5. It runs `docker compose --project-name <project> -f chapters/<scenario>/docker-compose.yml up -d --remove-orphans`.
6. It waits until everything runs (see [The wait](#the-wait)), unless you give `--wait 0`.

`nobs lab destroy -s <scenario>` runs these steps:

1. It takes the stack of the scenario down and removes its volumes.
2. It runs `containerlab destroy -t <topology> --cleanup`. When the topology sets a management network (`mgmt.network`) with a name other than the network of step 3, nobs does not remove it, and it can stay. To remove it, run `docker network rm <name>`.
3. It removes the network that `deploy` uses. nobs finds its name as `deploy` does: `LAB_NETWORK_NAME`, else the `network` key of the `[devices]` block of `nobs.toml`, else `network-observability`. nobs lists the Docker networks. When the network does not exist, nobs prints nothing. This happens when the topology uses that network as its management network, because step 2 then removed it. When a container is attached to the network, nobs prints `lab destroy: network <network> is still in use, kept` and keeps the network. This counts a running container, a stopped one and one that was only created. To find it, run `docker ps -a --filter network=<network>`. Remove it, then run `destroy` again. Otherwise nobs prints `lab destroy: removing network <network>` and runs `docker network rm <network>`. `destroy` and `purge` take no `--network-name` flag, so they do not know a network that was named only by `deploy --network-name`. To name it for every command, use `LAB_NETWORK_NAME` or the `network` key of the `[devices]` block of `nobs.toml`.

`nobs lab purge` runs these steps:

1. For each scenario, in name order, it takes the stack down and removes its volumes. When a stack fails, nobs reports it and goes on with the next scenario.
2. It lists the containers with `docker ps -a`. It runs `containerlab destroy -t <topology> --cleanup` once, and only when a node container of the topology exists. Without a node container, it prints `lab purge: no lab nodes to destroy`.
3. Only when every step before passed, it removes the network as step 3 of `destroy` does. Its lines start with `lab purge:`.

`nobs lab show -s <scenario>` runs these steps:

1. It runs `docker compose --project-name <project> -f chapters/<scenario>/docker-compose.yml ps --all`.
2. It runs `containerlab inspect -t <topology>`.

`show` prints no line of its own. You see the output of Docker Compose and containerlab.

`nobs lab prepare -s <scenario>` runs these steps:

1. It lists the containers with `docker ps -a`. When the listing fails, the command stops and nothing has changed.
2. It checks that Docker has the image of each node. The topology names that image on the node, on the node's kind or in its defaults (see [The image check](#the-image-check)).
3. It runs the steps of `nobs lab purge`, with the same topology file: it takes the stack of every scenario down and removes its volumes, then destroys the topology once, and only when a node container exists, then removes the network that its deploy steps use.
4. It runs the steps of `nobs lab deploy` that follow the image check, with the same topology file: the clash check, the network (it creates the network again when the purge removed it), `containerlab deploy`, `compose up` and the wait.

`nobs lab update [SERVICE...] -s <scenario>` runs these steps. `SERVICE...` is zero or more service names; with none, the command works on all services of the scenario, and `[SERVICE...]` is left out of the commands below.

1. It runs `docker compose --project-name <project> -f chapters/<scenario>/docker-compose.yml rm --stop --force --volumes [SERVICE...]`. This stops the containers and removes them with their anonymous volumes. An anonymous volume is a volume without a name, which Docker made for one container. A volume with a name stays.
2. It runs `docker compose --project-name <project> -f chapters/<scenario>/docker-compose.yml up -d --remove-orphans [SERVICE...]`.
3. It waits until the services run (see [The wait](#the-wait)), unless you give `--wait 0`.

`nobs lab rebuild [SERVICE...] -s <scenario>` runs these steps, with `SERVICE...` as for `update`:

1. It runs `docker compose --project-name <project> -f chapters/<scenario>/docker-compose.yml stop [SERVICE...]`.
2. It runs `docker compose --project-name <project> -f chapters/<scenario>/docker-compose.yml build [SERVICE...]`.
3. It runs `docker compose --project-name <project> -f chapters/<scenario>/docker-compose.yml up -d --remove-orphans [SERVICE...]`.
4. It waits until the services run (see [The wait](#the-wait)), unless you give `--wait 0`.

`update` and `rebuild` do not read the topology file and do not run containerlab, so they take no `--topology`, `--sudo`, `--no-sudo` or `--sudo-no-prompt`.

### Flags and variables

nobs takes each setting from the first source that has it: the flag, then the variable, then the `nobs.toml` setting, then the default.

| Flag | Variable | `nobs.toml` setting | Default | Commands |
|---|---|---|---|---|
| `-s`, `--scenario NAME` | `LAB_SCENARIO` | none | none: nobs stops with exit 2 | `deploy`, `destroy`, `show`, `prepare`, `update`, `rebuild` |
| `SERVICE...` (zero or more names, not a flag) | none | none | none: all services of the scenario | `update`, `rebuild` |
| `--topology FILE` | none | `topology` of `[devices]` | `containerlab/lab.yml` | `deploy`, `destroy`, `purge`, `show`, `prepare` |
| `--sudo`, `--no-sudo` | `LAB_SUDO` | none | no `sudo` | `deploy`, `destroy`, `purge`, `show`, `prepare` |
| `--sudo-no-prompt` | none | none | off (`sudo` may ask) | `deploy`, `destroy`, `purge`, `show`, `prepare` |
| `--network-name NAME` | `LAB_NETWORK_NAME` | `network` of `[devices]` | `network-observability` | `deploy`, `prepare` |
| `--subnet CIDR` | `LAB_SUBNET` | none | `198.51.100.0/24` | `deploy`, `prepare` |
| `--wait SECONDS` | none | none | `300` | `deploy`, `prepare`, `update`, `rebuild` |
| none | none | `project` | `netobs` | all seven (the project name) |

A blank flag or variable, one that is empty or holds only spaces, counts as not set. nobs reads the variables from the shell and from the `.env` file of the lab folder. The shell wins over `.env`. `--environment` and `NOBS_ENVIRONMENT` work as in [Where nobs runs from](#where-nobs-runs-from).

- `purge` takes only `--sudo`, `--no-sudo`, `--sudo-no-prompt` and `--topology`.
- `update` and `rebuild` take only `-s`, `--scenario`, `--wait` and the service names.
- When you give both `--sudo` and `--no-sudo`, the last one wins.
- `LAB_SUDO` accepts `1`, `true`, `yes` and `on`, and `0`, `false`, `no` and `off`, in capital or small letters, with spaces around them allowed. Any other value stops nobs with exit 2.
- A relative `--topology` path starts at the lab folder. This differs from `nobs containerlab`, whose `TOPOLOGY` starts at the current folder.
- `--wait SECONDS` is the time `deploy` and `prepare` wait for the lab to be ready. For `update` and `rebuild`, it is the time they wait for the services only. `0` means no wait.

`--sudo-no-prompt` makes `sudo` fail instead of asking for a password. It works only when sudo is on, with `--sudo` or `LAB_SUDO`; with sudo off, it does nothing. With the flag, nobs gives `-n` to every `sudo` it runs: `-n` is the `sudo` flag that fails when a password is needed. Before any Docker read or change, nobs checks once that `sudo` can run without a password. It runs `sudo -n containerlab version`, with the same `--preserve-env` as the other steps, and when that fails, `sudo -n true`. Only when both fail, nobs prints `nobs: lab <command>: sudo needs a password and cannot ask for it here; run sudo -v in this terminal, then try again` on standard error and exits with 1. Nothing has changed. Above that line, `sudo` prints its own line, `sudo: a password is required`, once. When `sudo` needs no password, nothing new prints. When a containerlab step fails later for another reason, nobs prints the normal `failed` line of that step. Without the flag, `sudo` may ask for a password in the terminal.

### The clash check

Before `deploy` changes anything, it lists the containers with `docker ps -a`. It refuses to go on in two cases:

- a node container of the topology already exists;
- the project (`netobs` by default) already has containers.

One project name means one scenario runs at a time. So stop the other scenario first, with `nobs lab destroy -s <scenario>` or `nobs lab purge`. A listing that fails stops `deploy` too.

containerlab names the container of a node from the `name` of the topology, the name of the node and the optional `prefix` of the topology:

| `prefix` in the topology | Container name |
|---|---|
| no `prefix` | `clab-<name>-<node>` |
| `prefix: ""` | `<node>` |
| `prefix: __lab-name` | `<name>-<node>` |
| any other `prefix` | `<prefix>-<name>-<node>` |

The check does not look at the fixed container names (`container_name`) or the published ports in the compose file of a chapter. When one of them clashes, Docker fails at `compose up`, and nobs stops there with that step named.

### The image check

Before `deploy` or `prepare` changes anything, nobs checks that Docker has the image of each node of the topology. An image is the packaged program that a container runs. A registry is a server that stores images. When an image is missing, the command stops with exit 1 and nothing has changed.

nobs finds the image of a node in the topology file: the `image` of the node itself, else the `image` of its kind under `topology.kinds`, else the `image` under `topology.defaults`. It replaces the `${NAME}` forms in the image with the values that containerlab would get: the value in the shell first, then the value in the `.env` file of the lab folder. Then it asks Docker for each image with `docker image inspect`. When that fails for an image, nobs counts the image as missing. nobs asks once for each different image, and names every node that uses it.

nobs supports these forms in an image:

- `${NAME}` gives the value of `NAME`.
- `${NAME:-default}` and `${NAME:=default}` give the value, or the default when `NAME` is not set or is empty.
- `${NAME-default}` and `${NAME=default}` give the value, or the default only when `NAME` is not set.
- `$$` gives one `$`.

Any other `$` form, such as `$NAME`, stops the command, and so does a variable that is not set and has no default. In each case nobs prints `nobs: cannot read topology file: <path>: <reason>`, and the reason names the node, and the variable or the form. A node that names no image in any of these places is not checked, and containerlab decides about it.

For each missing image, nobs prints a line to standard error, then one or more lines that start with two spaces. The line says `lab deploy` or `lab prepare`, as the command you ran. When several nodes use the image, it says `nodes` and lists them separated by `, `. Here is a registry image with a variable in the topology (`image: ${SRL_IMAGE:-ghcr.io/nokia/srlinux:24.10.1}`), and then the same image without a variable:

```
nobs: lab deploy: image ghcr.io/nokia/srlinux:24.10.1 of node srl1 is not present
  pull it with: docker pull ghcr.io/nokia/srlinux:24.10.1
  or set SRL_IMAGE to an image that is present
```

```
nobs: lab deploy: image ghcr.io/nokia/srlinux:24.10.1 of node srl1 is not present
  pull it with: docker pull ghcr.io/nokia/srlinux:24.10.1
```

For a node of kind `ceos` or `arista_ceos`, nobs prints an import line instead of the `pull it with` line. The book lab reads the image from `${CEOS_IMAGE:-ceos:image}`. Below are three cases. In the first, `CEOS_IMAGE` is not set. In the second, `CEOS_IMAGE=ceos:4.32.0F` is set, but that image is not imported. In the third, the topology has no variable (`image: ceos:4.32.0F`). When the variable is set and not empty, the import line ends with the image itself, and there is no `then set` line.

```
nobs: lab deploy: image ceos:image of nodes ceos1, ceos2 is not present
  Arista cEOS is not on a registry: download cEOS64-lab-<version>.tar.xz (x86_64) or cEOSarm-lab-<version>.tar.xz (arm64, the file for clab) from arista.com (an account is needed), then run: docker import <file> ceos:<version>
  then set CEOS_IMAGE=ceos:<version>
```

```
nobs: lab deploy: image ceos:4.32.0F of nodes ceos1, ceos2 is not present
  Arista cEOS is not on a registry: download cEOS64-lab-<version>.tar.xz (x86_64) or cEOSarm-lab-<version>.tar.xz (arm64, the file for clab) from arista.com (an account is needed), then run: docker import <file> ceos:4.32.0F
```

```
nobs: lab deploy: image ceos:4.32.0F of node ceos1 is not present
  Arista cEOS is not on a registry: download cEOS64-lab-<version>.tar.xz (x86_64) or cEOSarm-lab-<version>.tar.xz (arm64, the file for clab) from arista.com (an account is needed), then run: docker import <file> ceos:4.32.0F
```

The import line is written for a shell inside `clab`. From the Mac, put `orb -m clab` before it, as in [Before the first deploy with cEOS](#before-the-first-deploy-with-ceos).

nobs shows the error output of Docker as it is. So Docker's own text, for example `Error response from daemon: No such image: ceos:image`, appears above the lines of nobs, once for each image that is missing. When nobs cannot start `docker`, it prints `nobs: lab <command>: cannot run docker: <error>` and exits with 1.

#### Before the first deploy with cEOS

Arista cEOS is the container image of the Arista switch. It is not on a registry, so import it once. The Docker engine that nobs asks is the one inside the Linux machine `clab`, so run the commands inside `clab` too (see [Commands](#commands)).

1. Download the cEOS file from arista.com. You need an Arista account. Arista has two files: `cEOS64-lab-<version>.tar.xz` for x86_64 and `cEOSarm-lab-<version>.tar.xz` for arm64. arm64, also called aarch64, is the processor type of `clab`. So `clab` needs the arm64 file, `cEOSarm-lab-<version>.tar.xz`. In step 2, use the version of the file you downloaded as `<version>`.
2. Import the file into Docker, where `<folder>` is the full path of the folder that holds the file: `orb -m clab docker import <folder>/cEOSarm-lab-<version>.tar.xz ceos:<version>`. A folder on the Mac works, because `clab` sees the Mac files at the same path.
3. Give nobs the name of the image with the variable `CEOS_IMAGE`, because the topology of the book lab reads `${CEOS_IMAGE:-ceos:image}`. Without the variable, nobs looks for the image `ceos:image`. Set it in the `.env` file of the lab folder, as the line `CEOS_IMAGE=ceos:<version>`, or in the command, as in `orb -m clab env CEOS_IMAGE=ceos:<version> <path> lab deploy -s <scenario>`. A variable set in the Mac shell does not reach a command run inside `clab`.
4. Run `deploy` or `prepare`. nobs finds the image and goes on.

With `--sudo`, nobs passes `CEOS_IMAGE` on to containerlab: it names the variable in `--preserve-env`, so sudo keeps it.

### The wait

After `compose up`, `deploy` and `prepare` wait until the lab is ready. The lab is ready when all of these are true:

- the stack lists at least one service;
- each service is `running`, and `healthy` when it has a health check;
- each node of the topology is `running`. A node that does not exist is not ready.

`update` and `rebuild` wait after their `compose up` for the services they touched: the ones you named, else all services of the scenario. They check no node. A service is ready when it is `running`, and `healthy` when it has a health check. A name that `compose ps` does not list shows as `<name> (missing)` and never becomes ready. With no name given, the stack must list at least one service.

nobs checks at once and then every 5 seconds, until `--wait` seconds have passed. When the lab is still not ready then, nobs prints the `not ready after` line below and exits with 1. A chapter whose services stop on their own never becomes ready, so use `--wait 0` for it. This holds for `update` and `rebuild` too, and `--wait 0` skips their wait.

### The lines nobs prints

The lines below go to standard output. `<topology>` is the path nobs gave to containerlab. When nobs finds the lab folder itself, this is a full path; when you give `--environment` or `NOBS_ENVIRONMENT` as a relative path, it is relative too. The success lines appear only when every step before them passed.

| Line | When it appears | Success line |
|---|---|---|
| `lab deploy: network <network> exists, kept` | the network exists | no |
| `lab deploy: creating network <network> (<subnet>)` | the network does not exist | no |
| `lab deploy: deploying topology <topology>` | before `containerlab deploy` | no |
| `lab deploy: starting <scenario> (project <project>)` | before `compose up` | no |
| `lab deploy: waiting for <services> services and <nodes> nodes (up to <seconds>s)` | after the first check of the wait; not with `--wait 0`; a count of 1 says `service` or `node` | no |
| `lab <command>: waiting for <count> services (up to <seconds>s)` | `update` and `rebuild`, after the first check of the wait; not with `--wait 0`; `<count>` is the number of names you gave, else the number of services that `compose ps` lists; when it is 1, the line says `service` | no |
| `lab <command>: ready after <seconds>s` | the lab or the services are ready; `<command>` is `deploy` (also inside `prepare`), `update` or `rebuild` | no |
| `lab deployed: scenario <scenario>` | the last line of `deploy` | yes |
| `lab destroy: stopping <scenario> (project <project>)` | before the stack goes down | no |
| `lab destroy: destroying topology <topology>` | before `containerlab destroy` | no |
| `lab destroy: network <network> is still in use, kept` | a container, running or stopped, is attached to the network | no |
| `lab destroy: removing network <network>` | before `docker network rm` | no |
| `lab destroyed: scenario <scenario>` | the last line of `destroy` | yes |
| `lab purge: <scenario>` | before the stack of that scenario goes down | no |
| `lab purge: no lab nodes to destroy` | no node container of the topology exists | no |
| `lab purge: destroying topology <topology>` | before `containerlab destroy` | no |
| `lab purge: network <network> is still in use, kept` | every step before passed, and a container, running or stopped, is attached to the network | no |
| `lab purge: removing network <network>` | every step before passed; before `docker network rm` | no |
| `lab purged: <count> scenarios` | the last line of `purge`; `<count>` is the number of scenarios; when it is 1, the line says `scenario` | yes |
| `lab prepare: scenario <scenario>` | after the image check, before the purge part of `prepare` | no |
| `lab prepared: scenario <scenario>` | the last line of `prepare` | yes |
| `lab update: removing <services> (project <project>)` | before `compose rm`; `<services>` is the names you gave, separated by `, `, or `all services` | no |
| `lab update: starting <services>` | before `compose up` | no |
| `lab updated: scenario <scenario>` | the last line of `update` | yes |
| `lab rebuild: stopping <services>` | before `compose stop` | no |
| `lab rebuild: building <services>` | before `compose build` | no |
| `lab rebuild: starting <services>` | before `compose up` | no |
| `lab rebuilt: scenario <scenario>` | the last line of `rebuild` | yes |

`prepare` prints `lab prepare: scenario <scenario>`, then the lines of `purge` and of `deploy` as the tables show them (including `lab purged` and `lab deployed`), then `lab prepared: scenario <scenario>`. Only the `lab prepared` line shows that the whole `prepare` passed.

The lines below go to standard error. `<command>` is the command you ran. Inside `prepare` it changes along the way: it is `prepare` for the container listing and the image check, `purge` for the purge part, and `deploy` from the clash check to the end.

| Line | Exit code | When it appears |
|---|---|---|
| `nobs: lab commands need the book lab (chapters/ and containerlab/lab.yml); <folder> is an environment with a nobs.toml` | 1 | the lab folder has a `nobs.toml` and is not a book lab; it says `a labcli lab` for a labcli lab |
| `nobs: lab <command> needs --scenario NAME or LAB_SCENARIO` | 2 | no scenario was given; a line `known: <names>`, with the scenarios separated by `, `, follows when there are any |
| `nobs: no scenario named <name> under <folder>/chapters` | 1 | the scenario is not in `chapters/`; the `known:` line follows when there are any scenarios |
| `nobs: lab <command>: cannot list scenarios: <error>` | 1 | nobs cannot read the `chapters/` folder |
| `nobs: LAB_SUDO must be true or false, not <value>` | 2 | `LAB_SUDO` holds another word |
| `nobs: lab <command>: sudo needs a password and cannot ask for it here; run sudo -v in this terminal, then try again` | 1 | sudo is on, `--sudo-no-prompt` is given, and `sudo` cannot run without a password; `sudo`'s own line `sudo: a password is required` shows above it once |
| `nobs: topology file not found: <path>` | 1 | the topology file does not exist |
| `nobs: cannot read topology file: <path>: <error>` | 1 | the file cannot be read; for `deploy`, `prepare` and `purge`, also when it has no `name` or no `topology` with `nodes` (`destroy` and `show` give such a file to containerlab, which reports it); for `deploy` and `prepare`, also when the image check finds an unset variable with no default, or an unsupported `$` form |
| `nobs: lab deploy: node containers already exist (<names>); run nobs lab destroy first` | 1 | the clash check found node containers |
| `nobs: lab deploy: project <project> already has containers (<names>); run nobs lab destroy -s <scenario> first, or nobs lab purge` | 1 | the clash check found containers of the project |
| `nobs: lab <command>: image <image> of node <node> is not present` | 1 | the image check found a missing image; `nodes <nodes>` stands for `node <node>` when several nodes use the image, and indented lines follow (see [The image check](#the-image-check)) |
| `nobs: lab <command>: cannot run docker: <error>` | 1 | during the image check, nobs could not start `docker` |
| `nobs: lab <command>: cannot list <what>: <reason>` | 1 | a listing failed; `<what>` is `containers`, `networks`, `containers of project <project>` or `containers of network <network>`, and `<reason>` is `exit <code>` or `cannot run docker: <error>` |
| `nobs: lab <command>: <step> failed (exit <code>)` | `<code>` | a step ran and exited with a code that is not 0 |
| `nobs: lab <command>: <step> failed: cannot run <program>: <error>` | 1 | nobs could not start the program of a step |
| `nobs: lab <command>: cannot read <step> output: <error>` | 1 | during the wait, the answer of `compose ps` or `containerlab inspect` is not readable |
| `nobs: lab <command>: not ready after <seconds>s: <waiting>` | 1 | the lab or the services were not ready in time; `<waiting>` lists, separated by `, `, `no services listed`, `<service> (<state>/<health>)`, `<service> (missing)`, `<node> (<state>)` and `<node> (missing)`; the nodes appear only for `deploy` and `prepare` |

`<step>` is one of `network create`, `containerlab deploy`, `compose up`, `compose ps`, `containerlab inspect`, `compose down`, `containerlab destroy`, `network rm`, `compose rm`, `compose stop` and `compose build`. A missing lab folder, or a `nobs.toml` nobs cannot read, stops the command as described in [Where nobs runs from](#where-nobs-runs-from).

### Failures and exit codes

| Exit code | Meaning |
|---|---|
| 0 | every step passed |
| the code of the step | a step failed: nobs prints `nobs: lab <command>: <step> failed (exit <code>)` and exits with the code of that step |
| 1 | an error of nobs itself: no book lab, unknown scenario, a topology file that is missing or unreadable, a clash, a node image that is not present, `sudo` that needs a password with `--sudo-no-prompt`, a listing that failed, a program that could not start, or a lab or services not ready in time |
| 2 | a usage error: no scenario, or a bad `LAB_SUDO` |

After a failed step, nothing after it runs, and nothing is undone. So after a failed `deploy`, run `nobs lab destroy -s <scenario>`. `purge` is the exception: it goes on after a failed stack, prints each failure, and exits with the code of the first step that failed. Then it does not remove the network.

Other cases, for `prepare`, `update`, `rebuild` and the image check:

- A missing node image stops `deploy` and `prepare` with exit 1 before any step runs. Nothing has changed.
- A failed step in `update` or `rebuild` stops the command and exits with the code of that step. nobs prints no `lab updated` or `lab rebuilt` line.
- In `prepare`, a failed purge step is named `lab purge`, and a failed deploy step is named `lab deploy`. The purge part goes on after a failed stack as `purge` does, and then `prepare` stops. nobs prints no `lab prepared` line.
- When Docker cannot be reached, the listing fails and nobs prints `nobs: lab <command>: cannot list containers: exit <code>`, or `cannot list containers: cannot run docker: <error>` when it cannot start `docker`. The command exits with 1. In `prepare`, this is the first step, so nothing has changed.

### Differences from netobs

- nobs stops at the first failed step and never says the lab is deployed after a failure. netobs went on and always printed "Lab environment deployed".
- nobs waits until the lab is ready. netobs did not wait.
- nobs checks for clashes before `deploy` changes anything.
- nobs does not pass the `--verbose` flag of Docker Compose, even with `nobs --verbose`. In `rebuild`, `nobs --verbose` only shows the whole build log, which nobs otherwise folds to a count of lines.
- `show` lists stopped containers too, because it runs `ps --all`.
- `purge` destroys the topology once, not once for each scenario. It goes on after a failed stack and reports it.
- `purge` takes `--topology`.
- nobs lists the scenarios from the folder, not from a fixed list.
- `prepare` creates the network when it is missing, where the `prepare` of netobs does not, and `prepare` destroys the topology once.
- `prepare` uses the same `--topology` for the purge and the deploy. The purge of netobs always uses the default topology.
- `update` and `rebuild` accept no service, which means all services of the scenario. netobs needs at least one.
- `update` and `rebuild` wait until the services run. netobs did not wait.
- In `prepare`, `update` and `rebuild`, nobs stops at the first failed step. netobs prints "prepared", "updated" or "rebuilt" whatever happened.
- nobs checks the images of the nodes before `deploy` and `prepare` change anything. With netobs, containerlab pulls a missing registry image during the deploy, and a missing cEOS image fails late, after the network is made.
- `nobs lab update` is not `nobs docker update`. `nobs lab update` removes the containers with their anonymous volumes and starts them again. `nobs docker update`, the `docker update` of labcli, pulls the images and then recreates the containers with `up --force-recreate`. Use `nobs lab update` after you change the config files of a service.

### Example

This `deploy` of the scenario `ch1` of the test lab in `tests/fixtures/book-lab` creates the network, because it does not exist yet. Docker, containerlab and Docker Compose print their own output between the lines of nobs, and the `...` marks it. `<lab>` is the full path of the lab folder, and `<seconds>` varies.

```
$ orb -m clab <path> --environment <lab> lab deploy -s ch1 --sudo --network-name nobs-t-net --subnet 203.0.113.0/24
lab deploy: creating network nobs-t-net (203.0.113.0/24)
...
lab deploy: deploying topology <lab>/containerlab/lab.yml
...
lab deploy: starting ch1 (project netobs)
...
lab deploy: waiting for 1 service and 2 nodes (up to 300s)
lab deploy: ready after <seconds>s
lab deployed: scenario ch1
```

Then `destroy` takes the stack down and destroys the topology. containerlab removes the network `nobs-t-net` in this step, because it is the management network of that topology. Then nobs looks for the network named by `LAB_NETWORK_NAME`, else by the `network` key of the `[devices]` block of `nobs.toml`, else `network-observability`, because `destroy` takes no `--network-name`. The test lab has no `nobs.toml`, so without `LAB_NETWORK_NAME` nobs looks for `network-observability`. When that network does not exist, nobs prints nothing more:

```
$ orb -m clab <path> --environment <lab> lab destroy -s ch1 --sudo
lab destroy: stopping ch1 (project netobs)
...
lab destroy: destroying topology <lab>/containerlab/lab.yml
...
lab destroyed: scenario ch1
```

## Utils

Nautobot is a source of truth: a web service that stores the devices, interfaces and addresses of a network. The `nobs utils` group has two commands that work on it. `load-nautobot` writes the devices, interfaces, addresses and prefixes of the book lab into Nautobot. `delete-nautobot` empties the part of Nautobot that `load-nautobot` fills, and objects that you added to that part are removed too (see [What delete-nautobot removes](#what-delete-nautobot-removes)). nobs speaks plain HTTP to Nautobot: an `http://` address, with no encryption.

| Command | What it does |
|---|---|
| `nobs utils load-nautobot` | reads the topology file and the lab variables file, then creates the objects that are missing in Nautobot and updates the ones that exist, so you can run it again |
| `nobs utils delete-nautobot` | empties what `load-nautobot` creates in Nautobot: every device in the location `lab`, every prefix and address in the namespace `lab-default`, then the other objects that the load writes, such as the location, the role and the statuses (see [What delete-nautobot removes](#what-delete-nautobot-removes)) |

Both commands run in the book lab folder. nobs finds the folder as it does for `nobs lab` (see [Where nobs runs from](#where-nobs-runs-from)), and `--environment` or `NOBS_ENVIRONMENT` sets it. In another folder with a `nobs.toml` or in a labcli lab, the commands stop with the refusal line shown under [Errors](#errors-of-utils).

| Command | Flag | What it does |
|---|---|---|
| both | `--environment PATH` | gives the lab folder to use instead of the one nobs finds |
| both | `--nautobot-url URL` | gives the address of Nautobot |
| both | `--nautobot-token TOKEN` | gives the token: the secret key that lets nobs use Nautobot |
| `load-nautobot` | `--topology FILE` | gives the topology file; the default is the `topology` key of the `[devices]` block of `nobs.toml`, else `containerlab/lab.yml` |
| `load-nautobot` | `--extra-topology-vars FILE` | gives the lab variables file; the default is `containerlab/lab_vars.yml` |

nobs finds the address and the token in this order: the flag, then the variable, then the default.

| Value | Flag | Variable | Default |
|---|---|---|---|
| the address of Nautobot | `--nautobot-url URL` | `NAUTOBOT_URL` | `http://localhost:8080` |
| the token | `--nautobot-token TOKEN` | `NAUTOBOT_SUPERUSER_API_TOKEN` | none |

A variable can be set in the shell or in the `.env` file of the lab folder; the shell wins. A flag or a variable that is empty or only spaces counts as not given. A token you give with `--nautobot-token` is on the command line of nobs itself, and a list of processes shows it. So keep the token in the `.env` file. A trailing `/` of the address is dropped.

### The two files

A relative path starts at the lab folder, as for `--topology` of `nobs lab deploy`. An absolute path is used as it is.

The topology file is a containerlab topology. It must have `topology.nodes` and `mgmt.ipv4-subnet`, the subnet of the management network. The kind of a node is its `kind` in the topology or in the lab variables file, else `topology.defaults.kind`.

The lab variables file has a list `prefixes`, a map `nodes`, and optionally the top-level key `observability_intent` with `bgp` under it. Each node of the topology needs an entry under `nodes`, and each entry under `nodes` needs a node in the topology. This is a small file of that shape:

```yaml
prefixes:
  - prefix: 10.0.0.0/24
    name: lab-links
nodes:
  srl1:
    mgmt-ipv4: 172.20.20.11
    interfaces:
      - name: ethernet-1/1
        role: p2p
        ipv4: 10.0.0.1/31
      - name: ethernet-1/2
        role: access
observability_intent:
  bgp:
    afi_safi:
      - ipv4-unicast
    intended_peers:
      srl1:
        - 10.0.0.0
```

Each prefix has a `prefix` and a `name`. Each interface has a `name` and a `role`, and optionally `ipv4`, one address or a list of addresses. nobs copies `afi_safi` and the peers of each device from `bgp` as they are. Without `bgp`, the devices get no peers.

nobs checks both files before it sends anything to Nautobot: that they are valid YAML, that the values it needs are there, that each prefix and address is IPv4, that the nodes of the two files match, and that each kind has a device type.

### What load-nautobot writes

`load-nautobot` writes these objects. It writes them in this order, and the table of its output lists them in the same order. From the devices on, it writes one device at a time, with its interfaces, its addresses and the assignment of each address to its interface.

| Object type | What it holds |
|---|---|
| `role` | `network_device`, the role of the devices |
| `manufacturer` | `Arista` and `Nokia` |
| `device type` | `cEOS` of Arista and `SRLinux` of Nokia |
| `location type` | `site` |
| `status` | `lab-active` and `Alerted` |
| `custom field` | `maintenance`, a true or false field of devices; a new device has `false` |
| `location` | `lab`, of the type `site` |
| `namespace` | `lab-default`, the namespace of the prefixes and addresses |
| `prefix` | each prefix of the lab variables file, and the management subnet of the topology with the name `lab-mgmt-prefix` |
| `device` | one device for each node of the topology, with its role, device type, location, status, and its `observability_intent.bgp` as local config context data |
| `interface` | each interface of the node, and `Management0` for the management address |
| `ip address` | each `ipv4` address of an interface, and the `mgmt-ipv4` address of the node |
| `ip address to interface` | the assignment of each address to its interface; the management address of a node is also the primary IPv4 address of its device |

nobs finds each object by its name or key, for example a device by its name, an interface by its device and its name, and an address by the address and its namespace. When the object exists, nobs updates it. Otherwise nobs creates it. So a second load creates nothing and updates every object. When more than one object matches, the load stops.

Each device gets the device type of its own kind. The kinds `ceos` and `arista_ceos` give the type `cEOS` of Arista, and the kinds `nokia_srlinux` and `srl` give the type `SRLinux` of Nokia. Any other kind stops the load.

An update leaves the `maintenance` field of a device as it is. nobs sets the field to `false` only when it creates the device.

`load-nautobot` prints one line for each object, as soon as nobs has created or updated it: `<kind> <display> created` or `<kind> <display> updated`, where `<kind>` is the object type of the table above and `<display>` is the name that Nautobot shows for the object. Then it prints one table and one last line:

```
Object type  Created  Updated  Total
...
Done: <n> objects across <k> types. Open Nautobot at <url>.
```

The table has one line for each object type, and `Total` is `Created` plus `Updated`. In the last line, `<n>` is the sum of the `Total` column, `<k>` is the number of object types in the table, always 13, and `<url>` is the address of Nautobot.

### What delete-nautobot removes

`delete-nautobot` empties what `load-nautobot` creates in Nautobot: every device in the location `lab`, every prefix and every address in the namespace `lab-default`, and then the namespace, the location, the location type, the two statuses, the custom field, the two device types, the two manufacturers and the role. A device that you add to the location `lab`, or an address that you add to the namespace `lab-default`, is removed too. It does not touch the statuses, roles or namespaces that Nautobot has of its own: it removes a status, a role or a namespace only by the names that the load writes. It reads every page of each list.

It removes the objects of each type in this order, and prints one line for each type as soon as it has removed them: `<kind>: <n> deleted`. The types are `ip address to interface`, `ip address`, `device`, `prefix`, `namespace`, `location`, `location type`, `status`, `custom field`, `device type`, `manufacturer` and `role`. It prints no line for interfaces. Nautobot removes the interfaces together with their device, so none is left after the delete. The last line is `Done: <n> objects deleted.`, where `<n>` is the sum of the lines above.

### Errors of utils

Each error ends the command with exit 1. nobs prints the line on standard error, the output a program uses for errors and warnings. `<command>` is `load-nautobot` or `delete-nautobot`.

| Line | When |
|---|---|
| `nobs: utils <command>: NAUTOBOT_SUPERUSER_API_TOKEN is required (set it in .env or pass --nautobot-token)` | no token is given |
| `nobs: utils <command>: <url>: this build of nobs has no TLS; use an http:// URL` | the address starts with `https://` |
| `nobs: utils load-nautobot: cannot read <path>: <reason>` | the topology file or the lab variables file cannot be read |
| `nobs: utils load-nautobot: <reason>` | the files do not have the shape nobs needs, or more than one object in Nautobot matches; for example `topology has no mgmt.ipv4-subnet` |
| `nobs: utils <command>: <METHOD> <path> failed: <status> <first line of the answer>` | Nautobot answers with a status outside 200 to 299 |
| `nobs: utils <command>: cannot reach <url>: <reason>` | nobs gets no answer from Nautobot |
| `nobs: utils <command> needs the book lab (chapters/ and containerlab/lab.yml); <dir> is an environment with a nobs.toml` | the folder has a `nobs.toml` and is not a book lab; for a labcli lab, the line ends with `is a labcli lab` |

nobs checks the folder first, then the token, then the address, then the two files, and only then sends requests. After an error, nobs prints no table and no `Done` line. The lines it printed before the error stay. nobs tries each request once.

### Differences from netobs

- A second `load-nautobot` updates the objects. In netobs, a second load fails.
- nobs gives each device the type of its own kind. netobs gave every device the SR Linux type.
- nobs checks both files before it sends anything.
- `delete-nautobot` reads every page and removes the `maintenance` custom field too. It empties what the load creates: every device in the location `lab`, every prefix and address in the namespace `lab-default`, and the other objects by the names the load writes. It leaves the objects that Nautobot has of its own. netobs deletes every object of each kind, the ones Nautobot has of its own included, and reads the first page only.
- nobs tries each request once. netobs retries.
- An update keeps the `maintenance` value of a device.
- A missing token or a missing file exits with 1. netobs exits with 2.
- nobs speaks `http://` only.

### Example

This example loads the lab of `tests/fixtures/book-lab` into the test Nautobot of `tests/fixtures/nautobot`, loads it a second time, and then deletes what it wrote. Start the test stack from the project folder with this command, which puts Nautobot on port 18080:

```
$ docker compose -f tests/fixtures/nautobot/docker-compose.yml --env-file tests/fixtures/nautobot/.env.example -p nobs-t-nautobot up -d
```

Nautobot needs a minute or two to start. Wait until http://localhost:18080 opens in a browser before the first load.

Then prepare a copy of the test lab. `<lab>` is the full path of that copy.

1. Copy the folder `tests/fixtures/book-lab` to `<lab>`.
2. Copy `tests/fixtures/nautobot/.env.example` to `<lab>/.env`. It holds `NAUTOBOT_SUPERUSER_API_TOKEN`, the token of the test Nautobot, so the commands below need no token flag.
3. Copy `<lab>/containerlab/lab.yml` to `<lab>/containerlab/lab-nautobot.yml`, and add `ipv4-subnet: 203.0.113.0/24` under `mgmt`. `load-nautobot` needs a management subnet, and the test topology has none.

The `...` marks progress lines that this page leaves out.

The first load creates every object:

```
$ nobs --environment <lab> utils load-nautobot --nautobot-url http://localhost:18080 --topology containerlab/lab-nautobot.yml
role network_device created
manufacturer Arista created
device type Arista cEOS created
...
device nobs-t-srl2 created
interface ethernet-1/1 (nobs-t-peer) created
ip address 192.0.2.1/31 created
ip address to interface 192.0.2.1/31 nobs-t-srl2 ethernet-1/1 created
ip address 203.0.113.12/32 created
interface Management0 (mgmt) created
ip address to interface 203.0.113.12/32 nobs-t-srl2 Management0 created
Object type              Created  Updated  Total
role                     1        0        1
manufacturer             2        0        2
device type              2        0        2
location type            1        0        1
status                   2        0        2
custom field             1        0        1
location                 1        0        1
namespace                1        0        1
prefix                   2        0        2
device                   2        0        2
interface                4        0        4
ip address               4        0        4
ip address to interface  4        0        4
Done: 27 objects across 13 types. Open Nautobot at http://localhost:18080.
```

The second load is the same command. Every line says `updated` instead of `created`, and the table shows that nothing is created again:

```
$ nobs --environment <lab> utils load-nautobot --nautobot-url http://localhost:18080 --topology containerlab/lab-nautobot.yml
role network_device updated
...
Object type              Created  Updated  Total
role                     0        1        1
manufacturer             0        2        2
device type              0        2        2
location type            0        1        1
status                   0        2        2
custom field             0        1        1
location                 0        1        1
namespace                0        1        1
prefix                   0        2        2
device                   0        2        2
interface                0        4        4
ip address               0        4        4
ip address to interface  0        4        4
Done: 27 objects across 13 types. Open Nautobot at http://localhost:18080.
```

Then `delete-nautobot` removes 23 objects. The 4 interfaces are not in this count, because Nautobot removes them with their devices:

```
$ nobs --environment <lab> utils delete-nautobot --nautobot-url http://localhost:18080
ip address to interface: 4 deleted
ip address: 4 deleted
device: 2 deleted
prefix: 2 deleted
namespace: 1 deleted
location: 1 deleted
location type: 1 deleted
status: 2 deleted
custom field: 1 deleted
device type: 2 deleted
manufacturer: 2 deleted
role: 1 deleted
Done: 23 objects deleted.
```

Remove the test stack when you are done:

```
$ docker compose -f tests/fixtures/nautobot/docker-compose.yml --env-file tests/fixtures/nautobot/.env.example -p nobs-t-nautobot down --volumes
```

## Project

A project file is one YAML file, `nobs_project.yml`, that you write by hand. YAML is a text format for settings, with one `key: value` per line and indentation for nesting. It describes one lab: the name, the management network, the nodes, the links between them and the data of the lab. The `nobs project` group writes the containerlab files of the lab from it. Containerlab is the program that starts the virtual network devices of a lab. A node is one device of the lab, and its kind (for example `nokia_srlinux`) tells containerlab which device it is. The management network is the Docker network through which you reach the nodes. The lab folder is the folder that holds the project file (see [Where nobs runs from](#where-nobs-runs-from)).

`nobs project render` writes three kinds of file under `containerlab/` in the lab folder. The topology is the file `lab.clab.yml`: the containerlab file that lists the nodes and the links. `lab_vars.yml` is the lab variables file: it has the shape that `nobs utils load-nautobot` reads (see [The two files](#the-two-files)). A startup configuration is the configuration that a node loads when it starts. nobs writes one for each node, `configs/<node>.cfg`, from a template: a text file with places that nobs fills in with the data of the node. You write two things by hand: the project file and the templates. nobs makes the three outputs from them, so the outputs agree with each other.

| Command | What it does |
|---|---|
| `nobs project render` | writes the topology, `lab_vars.yml` and one startup configuration for each node under `containerlab/` of the lab folder |
| `nobs project deploy` | writes the same files, then deploys the topology it just wrote with containerlab |

Both commands run in a lab folder. nobs finds the folder as for the other commands (see [Where nobs runs from](#where-nobs-runs-from)), and `--environment` or `NOBS_ENVIRONMENT` sets it. nobs reads the `.env` file of the lab folder first. `--project` does not make a folder a lab folder: the folder must still be one of the five kinds in [Where nobs runs from](#where-nobs-runs-from).

| Command | Flag | What it does |
|---|---|---|
| both | `--environment PATH` | gives the lab folder to use instead of the one nobs finds |
| both | `--project PATH` | gives the project file to read (default: `nobs_project.yml` in the lab folder); a relative path starts at the lab folder |
| `deploy` | `--sudo` | runs containerlab with sudo; this is on by default |
| `deploy` | `--no-sudo` | runs containerlab without sudo; sudo is on by default |
| `deploy` | `--sudo-no-prompt` | fails instead of asking for a password when sudo needs one |
| `render` | `--check` | writes nothing; lists each file that is missing or different, and exits 1 if there is one |

`--project`, `--sudo` and `--no-sudo` belong to the group and go before `render` or `deploy`, as in `nobs project --no-sudo deploy`. `--check` goes after `render`, and `--sudo-no-prompt` goes after `deploy`, as in `nobs project deploy --sudo-no-prompt`.

With `--sudo-no-prompt`, `deploy` runs containerlab as `sudo -n`. Before it writes any file, it checks that `sudo` can run without a password. When it cannot, nobs writes nothing, runs nothing, prints `nobs: project deploy: sudo needs a password and cannot ask for it here; run sudo -v in this terminal, then try again` and exits with 1. With `--no-sudo`, `--sudo-no-prompt` changes nothing.

`render` prints `wrote <path>` for each file it writes, and exits with 0. The path is relative to the lab folder. The order is the topology, then `lab_vars.yml`, then the configurations in the order of the nodes in the project file.

`render --check` writes nothing. It prints `would write <path>` for each file that is missing or differs from what `render` would write. It exits with 1 when it printed a line. When every file is as `render` would write it, it prints nothing and exits with 0.

`deploy` writes the files as `render` does, with the same `wrote` lines. Then it runs containerlab on the topology it just wrote, the same way as `nobs containerlab deploy`. By default it runs `sudo --preserve-env=<names> containerlab deploy -t <lab>/containerlab/lab.clab.yml`. With `--no-sudo` it runs `containerlab deploy -t <lab>/containerlab/lab.clab.yml`. `<names>` are the variables that the written topology uses as `${NAME}`; for the example project below, the label gives `NOBS_T_LABEL`. The exit code of containerlab is the exit code of nobs. `deploy` never deploys a topology it did not just write.

nobs reads the project file and renders every template before it writes any file. So an error in the project file or in a template leaves the folder as it was.

### The project file

The project file has four parts.

| Key | Required | What it holds |
|---|---|---|
| `main.name` | yes | the name of the lab; containerlab uses it as the lab name |
| `main.description` | no | a text for the reader; nobs writes it nowhere |
| `main.mgmt.network` | yes | the Docker network that containerlab creates |
| `main.mgmt.subnet` | no | the subnet of that network; nobs writes it as `ipv4-subnet` in the topology, and gives each node whose entry in `vars` has `mgmt-ipv4` that address |
| `nodes` | yes | a list of node groups |
| `nodes[].kind` | yes | the containerlab kind of the group, for example `nokia_srlinux` for SR Linux |
| `nodes[].image` | yes | the container image of the group |
| `nodes[].labels` | no | labels of the group, a map from a name to a value; each node of the group gets them |
| `nodes[].nodes` | yes | the names of the nodes of the group, at least one; a name may appear once in the whole file |
| `links` | no | a map from a node name to a list of entries, each with `port`, `node_b` and `port_b` |
| `vars` | yes | the whole content of `lab_vars.yml`: `prefixes`, `nodes` with `mgmt-ipv4` and `interfaces` for each node, and `observability_intent` (see [The two files](#the-two-files)); nobs keeps your order |

Write each link once, under one of its two nodes. An entry gives one link in the topology: one `endpoints` pair, `<node>:<port>` and `<node_b>:<port_b>`. Both nodes must be listed in a node group.

A key that is not in the table is an error under `main`, `mgmt`, a node group and a link entry. It is also an error at the top of the file, where only `main`, `nodes`, `links` and `vars` are allowed. So nobs catches a misspelt key, for example `link:` in place of `links:`. `vars` is free: nobs does not check its keys. nobs reads `vars` as YAML values and writes them back in your order, so a plain value that YAML reads as a number or a boolean can change its spelling: `24.10` is written `24.1`, `yes` is written `true` and `0x1F` is written `31`. Put quotes around a value that must stay text, for example a version: `"24.10"`.

This is the project file of the example project in `tests/fixtures/project-two-node` (a test folder of nobs), whole:

```yaml
main:
  name: nobs-t-project
  description: Two SR Linux nodes with one link, for the tests of nobs project
  mgmt:
    network: nobs-t-net
    subnet: 203.0.113.0/24
nodes:
  - kind: nokia_srlinux
    image: ghcr.io/nokia/srlinux:latest
    labels:
      nobs-t-label: "${NOBS_T_LABEL:-unset}"
    nodes: [nobs-t-srl1, nobs-t-srl2]
links:
  nobs-t-srl1:
    - {port: e1-1, node_b: nobs-t-srl2, port_b: e1-1}
vars:
  prefixes:
    - prefix: 192.0.2.0/24
      name: nobs-t-links
  nodes:
    nobs-t-srl1:
      mgmt-ipv4: 203.0.113.11
      interfaces:
        - name: ethernet-1/1
          ipv4: 192.0.2.0/31
          role: nobs-t-peer
    nobs-t-srl2:
      mgmt-ipv4: 203.0.113.12
      interfaces:
        - name: ethernet-1/1
          ipv4: 192.0.2.1/31
          role: nobs-t-peer
  observability_intent:
    bgp:
      afi_safi: ipv4-unicast
      intended_peers:
        nobs-t-srl1:
          - peer_ip: 192.0.2.1
            remote_as: 65002
        nobs-t-srl2:
          - peer_ip: 192.0.2.0
            remote_as: 65001
```

### The template and its data

A template is a file in the `templates/` folder of the lab folder. nobs renders one template for each node, and the result is the startup configuration of the node. The kind of the node group picks the file:

| Kind | Template |
|---|---|
| `nokia_srlinux`, `srl` | `templates/srl.j2` |
| `ceos`, `arista_ceos` | `templates/ceos.j2` |
| any other kind | `templates/<kind>.j2` |

A template uses the Jinja2 syntax, a common template language (nobs uses the minijinja engine). `{{ name }}` puts in a value, and `{% for x in list %}` ... `{% endfor %}` repeats the lines between them once for each item. The trailing newline of the template stays in the output. The line of a `{% ... %}` tag leaves no blank line in the output.

A template sees this data for its node, both for the startup configuration of `nobs project render` and for `nobs device render`:

| Name | Value |
|---|---|
| `name` | the node name |
| `kind` | the kind of the node group |
| `mgmt_ipv4` | the `mgmt-ipv4` of the node in `vars`; not set when the node has none |
| `interfaces` | the `interfaces` list of the node in `vars`, as written; empty when the node has none |
| `sessions` | the list under `observability_intent.bgp.intended_peers` for the node, as written; empty when there is none |
| any other name | every other key of the entry of the node in `vars`, as written |

A variable that the template names and the data lacks is an error. The error names the variable, the template and the line, and nobs writes nothing. This is the shape of the text, when line 2 of `srl.j2` names `hostname`:

```
nobs: project: templates/srl.j2: undefined value: `hostname` is undefined (in srl.j2:2)
```

This is `templates/srl.j2` of the example project, whole:

```
set / system name host-name {{ name }}
{% for interface in interfaces %}
set / interface {{ interface.name }} admin-state enable
set / interface {{ interface.name }} subinterface 0 admin-state enable
set / interface {{ interface.name }} subinterface 0 ipv4 admin-state enable
set / interface {{ interface.name }} subinterface 0 ipv4 address {{ interface.ipv4 }}
set / network-instance default interface {{ interface.name }}.0
{% endfor %}
```

For `nobs-t-srl1`, `interfaces` holds one interface, and the template gives this `containerlab/configs/nobs-t-srl1.cfg`:

```
set / system name host-name nobs-t-srl1
set / interface ethernet-1/1 admin-state enable
set / interface ethernet-1/1 subinterface 0 admin-state enable
set / interface ethernet-1/1 subinterface 0 ipv4 admin-state enable
set / interface ethernet-1/1 subinterface 0 ipv4 address 192.0.2.0/31
set / network-instance default interface ethernet-1/1.0
```

### What render writes

From the project file above, `render` writes four files under `containerlab/`. The topology `containerlab/lab.clab.yml` is the file that `deploy` gives to containerlab:

```yaml
name: nobs-t-project
mgmt:
  network: nobs-t-net
  ipv4-subnet: 203.0.113.0/24
topology:
  nodes:
    nobs-t-srl1:
      kind: nokia_srlinux
      image: ghcr.io/nokia/srlinux:latest
      mgmt-ipv4: "203.0.113.11"
      startup-config: configs/nobs-t-srl1.cfg
      labels:
        nobs-t-label: ${NOBS_T_LABEL:-unset}
    nobs-t-srl2:
      kind: nokia_srlinux
      image: ghcr.io/nokia/srlinux:latest
      mgmt-ipv4: "203.0.113.12"
      startup-config: configs/nobs-t-srl2.cfg
      labels:
        nobs-t-label: ${NOBS_T_LABEL:-unset}
  links:
  - endpoints:
    - nobs-t-srl1:e1-1
    - nobs-t-srl2:e1-1
```

`containerlab/lab_vars.yml` is the `vars` part, the lab variables file:

```yaml
prefixes:
- prefix: 192.0.2.0/24
  name: nobs-t-links
nodes:
  nobs-t-srl1:
    mgmt-ipv4: "203.0.113.11"
    interfaces:
    - name: ethernet-1/1
      ipv4: 192.0.2.0/31
      role: nobs-t-peer
  nobs-t-srl2:
    mgmt-ipv4: "203.0.113.12"
    interfaces:
    - name: ethernet-1/1
      ipv4: 192.0.2.1/31
      role: nobs-t-peer
observability_intent:
  bgp:
    afi_safi: ipv4-unicast
    intended_peers:
      nobs-t-srl1:
      - peer_ip: "192.0.2.1"
        remote_as: 65002
      nobs-t-srl2:
      - peer_ip: "192.0.2.0"
        remote_as: 65001
```

The other two files are `containerlab/configs/nobs-t-srl1.cfg`, shown above, and `containerlab/configs/nobs-t-srl2.cfg`, made the same way from the data of `nobs-t-srl2`.

nobs writes the files in its own layout, not yours. It does not indent a list under its key, and it may add or drop quotes: `mgmt-ipv4` is in quotes above, and the label is in quotes in the project file only. The content is what matters. `render` replaces these files without asking, so do not edit them by hand and do not keep your own files under these names. You can delete the files `render` writes, and `render` writes them again, identical. nobs does not remove a file it no longer produces. When you rename a node, the old `.cfg` file stays; delete it by hand.

### Errors of project

Each error ends the command with exit 1. nobs prints the line on standard error. `<file>` is `nobs_project.yml`, or the path as you gave it to `--project`. `<n>` is a line number in the project file.

| Line | When |
|---|---|
| `nobs: project: no nobs_project.yml in <lab folder>` | the lab folder has no project file, and `--project` is not given |
| `nobs: project: no project file at <file>` | the file given with `--project` is missing |
| `nobs: project: cannot read <file>: <error>` | the file is there but nobs cannot open it, for example because of its permissions |
| `nobs: project: <file>: <error from the YAML reader>` | the file is not valid YAML, a required key other than `kind` is missing, or a key is not one of the known keys |
| `nobs: project: <file>: line <n>: node group without kind` | a node group has no `kind` |
| `nobs: project: <file>: line <n>: node group without nodes` | a node group has an empty `nodes` list |
| `nobs: project: <file>: line <n>: duplicate node name <name>` | a node name appears twice in the file |
| `nobs: project: <file>: line <n>: link from <node> to unknown node <node_b>` | a link names a `node_b` that no node group lists |
| `nobs: project: <file>: line <n>: link from unknown node <node>` | a link is written under a node name that no node group lists |
| `nobs: project: no template for kind <kind>: expected templates/<file>` | the template file of a kind is missing |
| `nobs: project: templates/<file>: <error from the template engine>` | a template is not valid, or names a variable the data lacks |
| `nobs: project: cannot write <path>: <error>` | nobs cannot write a file; `<path>` is relative to the lab folder |
| `nobs: project deploy: sudo needs a password and cannot ask for it here; run sudo -v in this terminal, then try again` | `deploy` with `--sudo-no-prompt`, and `sudo` cannot run without a password; nobs writes no file |
| `nobs: no environment at <path>` | `--environment` or `NOBS_ENVIRONMENT` names a folder that is not a lab folder |
| `nobs: no environment found from here` | nobs finds no lab folder from the current folder |
| `nobs: cannot run <program>: <error>` | `deploy` cannot start `<program>`: `sudo`, or `containerlab` with `--no-sudo` |

A wrong command line exits with 2. When containerlab starts and fails, its own exit code is the exit code of nobs. After a write error, the `wrote` lines already printed stay, and the files already written stay.

### Differences from labby

The four parts of the project file follow the project file of labby. nobs writes the topology and `lab_vars.yml` from code, not from a template. Only the configurations of the nodes come from templates. nobs uses no code of labby.

### Known limits

- nobs ships no template: you write `templates/<kind>.j2` yourself. The example project has an SR Linux template, `srl.j2`, only. A kind with no template file is an error, and nobs writes nothing.
- `deploy` needs containerlab on the machine where nobs runs, and by default sudo, as `nobs containerlab deploy` does (see [Commands](#commands)).
- In a lab that also has a hand-written `containerlab/lab.clab.yaml`, every command takes the `lab.clab.yml` that render writes, and the hand-written file is not used. The same holds for a `topology` setting in `nobs.toml`.
- A node of the topology with no entry under `nodes` in the `vars:` part of the project file has no intended configuration: `nobs device render` prints the `not found in the source of truth` line (see [Device](#device)).
- A value that the source of truth cannot read as its type, for example `asn: "65001"` (a text where a number belongs), renders in `nobs project render`. But `nobs device render` then fails with the line of the source of truth file.
- An integer above 9223372036854775807, the largest signed 64-bit integer, may render differently in `nobs project render` and in `nobs device render`.
- `nobs device render` does not work in an environment without containerlab nodes, such as one whose devices Sonda makes.

### Example

This example renders and deploys the lab of `tests/fixtures/project-two-node`. Prepare a copy first. `<lab>` is the full path of the copy.

1. Create the folder `<lab>`.
2. Copy `nobs_project.yml` and the folder `templates/` of `tests/fixtures/project-two-node` into `<lab>`.

The `...` marks output that this page leaves out.

`render` writes the four files:

```
$ nobs --environment <lab> project render
wrote containerlab/lab.clab.yml
wrote containerlab/lab_vars.yml
wrote containerlab/configs/nobs-t-srl1.cfg
wrote containerlab/configs/nobs-t-srl2.cfg
```

`render --check` prints nothing and exits with 0, because every file is as `render` would write it:

```
$ nobs --environment <lab> project render --check
$ echo $?
0
```

Change one line of `<lab>/containerlab/lab_vars.yml` by hand. Then `render --check` names the file and exits with 1:

```
$ nobs --environment <lab> project render --check
would write containerlab/lab_vars.yml
$ echo $?
1
```

`deploy` writes the four files again, then runs containerlab, which prints its own output. Run it inside `clab` with the Linux binary (see [Commands](#commands)):

```
$ nobs --environment <lab> project deploy
wrote containerlab/lab.clab.yml
wrote containerlab/lab_vars.yml
wrote containerlab/configs/nobs-t-srl1.cfg
wrote containerlab/configs/nobs-t-srl2.cfg
...
```

## Device

The `nobs device` group works on the devices of a lab: `check` on every device, the other commands on one. `fetch`, `run` and `shell` log in to the device over SSH, and print what the device answers or open a live shell on it. `push`, `flap` and `check` log in too. `push` and `flap` change the device only after a yes. `check` fetches every device and says which ones lack intended lines. `render` logs in to nothing and prints the intended configuration of the device, the configuration that the lab's template and data give for it. SSH is the usual way to log in to a network device and run a command on it. A shell is a command line, where you type commands one after another. `nobs device shell` opens the device's own shell. When this section says "set in the shell", it means your own shell, where you run nobs. This is not `nobs devices`, which lists the devices of an environment's source of truth.

| Command | What it does |
|---|---|
| `nobs device fetch NAME` | prints the running configuration of the device, one set line per setting |
| `nobs device run NAME COMMAND` | runs one command on the device and prints its answer |
| `nobs device shell NAME` | opens a shell on the device in this terminal, until the shell ends |
| `nobs device render NAME` | prints the intended configuration of the device: the lab's template for its kind, filled with its data from the source of truth |
| `nobs device check` | fetches every device in turn and says which ones lack intended lines; ends with 1 when a device differs or fails; with `--save FOLDER`, also writes each configuration nobs fetches, or why the fetch failed, to a file in this folder, and the folder must not exist |
| `nobs device push NAME` | sends the intended configuration of the device in one commit after a yes, fetches it again and prints the result line of `check`; ends with 0 only when the device is in sync after it |
| `nobs device flap NAME INTERFACE` | takes one interface of the device down after a yes, and the device brings it back by itself after the delay; with `--count N` it does it N times; ends with 0 only when the device shows the interface back after each flap |

On the screen, `g`, `s` and `P` on the devices workbench run `fetch`, `run` and `push` for the selected device, and `G` runs `check`. `F` opens a form, and after a yes runs `flap` for the interface in the form: the selected one on the Interfaces tab, or one you choose. `F` is not offered on an interface whose role in the source of truth is `loopback`: it runs nothing there and shows `flap is not offered on a loopback interface`.

`NAME` is the node name in the lab's topology file. `COMMAND` is one text: put it in quotes, and nobs hands it to the device with its spaces kept.

`nobs device flap NAME INTERFACE` takes one real interface of a lab device down for a short time, so the dashboards, the alerts and the flows have something real to show. `INTERFACE` is the device's own name of the interface, such as `ethernet-1/1`. This is not `nobs flap-interface`, which posts made-up telemetry to Sonda and touches no device. By default, the simulated flap (`nobs flap-interface`) shows the interface down for 60 seconds at a time, and the SSH flap (`nobs device flap`) takes it down for 5 seconds, once.

| Option | What it does |
|---|---|
| `--delay SECONDS` | the time the interface stays down; with a count above 1, also the time it stays up before the next flap; 1 to 300; default 5 |
| `--count N` | the number of flaps; 1 to 10; default 1 |
| `--yes` | flap without the question |

Before nobs sends anything, it asks a question on the standard error, for example `flap ethernet-1/1 on srl1 in book-lab, over SSH? It goes down for 5 seconds, 1 time; the device brings it back. y/n`. Only `y` is a yes.

For each flap, nobs sends one commit with the device's own timer. The device takes the "down" back by itself when the timer ends, also when nobs stops or the session breaks. nobs never sends an "up" and saves nothing, so a flap leaves no line in the configuration.

When the device took the first "down", nobs prints `flap started over SSH: <name> <interface> goes down for <n> seconds, <count> times` on the standard output. For each flap, nobs then prints two lines: `<name>  <interface> down for <n> seconds` when the device took the "down", and `<name>  <interface> back` when a read of the device shows the interface no longer disabled. nobs starts to read when the delay ends. When the last flap is back, nobs prints `flap done: <name> <interface> is back`.

```
$ nobs device flap srl1 ethernet-1/1 --yes --delay 20
flap started over SSH: srl1 ethernet-1/1 goes down for 20 seconds, 1 time
srl1  ethernet-1/1 down for 20 seconds
srl1  ethernet-1/1 back
flap done: srl1 ethernet-1/1 is back
```

While a timer runs, the device refuses a push or a second flap.

The device's words pass through: its output goes to the standard output of nobs and its error text to the standard error. nobs's own lines go to the standard error:

| Line | When | Exit code |
|---|---|---|
| none | the device showed the interface back after each flap | 0 |
| `nobs: flap: not done` | the answer to the question was not `y`; nobs sent nothing | 1 |
| `flap <interface> on <name> in <lab>, over SSH`, then `nobs: needs a yes; run it in a terminal, or add --yes` | the input is not a terminal and there is no `--yes`; nobs sent nothing | 1 |
| `nobs: flap <name>: not a node of <topology path>` | the topology file has no node with this name | 1 |
| `nobs: flap <name>: "<interface>" is not the name of one interface` | the interface name is empty, or holds a character the device could read as more than a name; on SR Linux a name may hold only ASCII letters, digits, `-` and `/`; nobs sent nothing | 1 |
| `nobs: flap <name>: <interface> is the management interface` | the interface is the management interface of the device, `mgmt0` on SR Linux; nobs sent nothing | 1 |
| `nobs: flap <name>: the delay must be 1 to 300 seconds` | `--delay` is outside its limits; nobs sent nothing | 1 |
| `nobs: flap <name>: the count must be 1 to 10` | `--count` is outside its limits; nobs sent nothing | 1 |
| `nobs: ssh <name>: …` | the node's kind has no driver, the login is missing, or the connection failed before nobs sent the change; the line is one of the `nobs: ssh` lines in the table below | 1 |
| `nobs: flap <name>: <interface> is disabled already; nothing sent` | the interface was disabled before the flap | 1 |
| the device's words, then `nobs: flap <name>: the device refused the flap; its configuration is as before` | the device refused the read before the flap, or the commit of a flap | 1 |
| a `nobs: ssh <name>: …` line, then `nobs: flap <name>: not known whether the device took the flap; it takes it back by itself after <n> seconds` | the session broke after nobs started to send the change | 3 |
| `nobs: flap <name>: not known whether <interface> is back`, after the `nobs: ssh <name>: …` line of a failed read, or after the device's words of the last refused read when there is one | after the delay, a read failed, or 10 reads one second apart did not show the interface back | 4 |

nobs checks the interface name, the management interface, the delay and the count before it looks for the login, so these four lines show also when no login is set. On the screen, `F` on an interface nobs refuses shows the same line at once, and asks no question and no login.

A usage error exits with 2.

```
$ nobs device fetch srl1
set / acl acl-filter cpm type ipv4 statistics-per-entry true
set / acl acl-filter cpm type ipv4 entry 10 match ipv4 protocol icmp
...
$ nobs device run srl1 "show version"
Hostname             : srl1
Chassis Type         : 7220 IXR-D2L
OS                   : SR Linux
...
$ nobs device run srl1 "show nonsense words"
Parsing error: Unknown token 'nonsense'. Options are [...]
$ echo $?
1
$ nobs device shell srl1
A:admin@srl1# quit
$ echo $?
0
```

`nobs device render` logs in to no device and writes no file: it prints the text to the standard output. Like the other commands of the group, it needs a lab with containerlab nodes, not an environment whose devices Sonda makes. Its source of truth is the one of the environment: the file of `[sot]` in a folder with a `nobs.toml`, else the file that [Where nobs runs from](#where-nobs-runs-from) names, such as `nobs_project.yml` in a project or `containerlab/lab_vars.yml` in the book lab. In a lab made by `nobs project`, right after `nobs project render`, its output equals `containerlab/configs/<name>.cfg`.

The commands that log in to a device work in a lab with containerlab nodes, on the machine that runs the lab: run them inside `clab` with the Linux binary (see [Commands](#commands)). None of the `nobs device` commands works in an environment without containerlab nodes, such as one whose devices Sonda makes, because those are not real devices. nobs finds the lab folder as the other commands do (see [Where nobs runs from](#where-nobs-runs-from)). It finds the node in the topology file, and then connects to the container name that containerlab gives the node.

nobs logs in with a user and a password, on port 22. It reads the user from `NETWORK_AGENT_USER` and the password from `NETWORK_AGENT_PASSWORD`. Put both in the `.env` file of the lab folder. A value set in the shell wins over the `.env` file. When one is missing, empty or only spaces, nobs names the two variables and opens no connection. nobs never prints the password.

In the screen, `g`, `G`, `s`, `P` and `F` ask on the key line for what is missing, `P` and `F` after their yes: first the user, then the password, which shows as one `•` for each character. nobs keeps a typed login in memory until you open another environment or close the screen. When the device refuses it, nobs shows the `authentication failed` line and asks again at the next `g`, `G`, `s`, `P` or `F`. nobs never asks for a login it finds in the shell or the `.env` file. When the device refuses that login, fix it there.

`fetch`, `run` and `shell` each open one connection. `fetch` and `run` connect, log in, run one command and close the connection. `shell` connects, logs in and keeps the connection until the shell on the device ends. nobs stops with an error when the device sends nothing for 10 seconds at one of these steps: while nobs connects and logs in, while `fetch` or `run` waits for the answer, and while `shell` waits for the device to open the shell. An open shell has no time limit.

`nobs device shell` needs a terminal: its input cannot be a file or a pipe. Until the device opens the shell, `Ctrl-C` ends nobs as usual. From then on, every key goes to the device as you press it, `Ctrl-C` included, and what the device sends goes to the terminal unchanged. nobs asks the device for a terminal of its own, with the size of your terminal and the type from `TERM` (`xterm` when `TERM` is not set, empty or only spaces). nobs checks the size of your terminal at least every 250 ms and gives the device the new size when it changes. End the shell on the device, for SR Linux with `quit`. nobs then exits with the exit status of the device's shell, and your terminal is as it was before.

A host key is the key a device shows so that the client knows it reaches the right device. nobs does not check the host key of a lab device: it accepts it, as containerlab does for its own nodes.

A driver is the part of nobs that knows the commands of one kind of device. Today only SR Linux has a driver (the kinds `nokia_srlinux` and `srl`). `fetch`, `run`, `shell`, `push`, `flap` and `check` need a driver, so `nobs device run`, `nobs device shell` and `nobs device flap` on a node of another kind also stop with the `no driver` line. `push` and `check` first read the intended configuration of the node, and only then look for its driver. So a node with no template, or with an error in its intended text, gets that message and not the `no driver` line; for `push`, so does an intended text with no line. When the intended text is good, `nobs device push` stops with the `no driver` line, and `nobs device check` says `failed: no driver for the kind <kind> yet` for that node. `render` needs no driver. For SR Linux, `fetch` runs `info flat` on the device. This is the flat form: one `set / ...` line for each setting, the form that the templates of a nobs project write. A value that holds line breaks, such as a certificate, goes on in further lines, because nobs prints what the device sends and changes nothing. To keep the configuration, redirect it to a file: `nobs device fetch srl1 > srl1.cfg`. The configuration holds password hashes, so do not commit that file.

What the device says passes through. For `fetch` and `run`, its output goes to the standard output of nobs and its error text to the standard error. For `shell`, nobs writes both to its standard output. For `fetch`, `run` and `shell`, the exit status of the device is the exit code of nobs. nobs's own errors go to the standard error and exit with 1. Each is one line, except the source of truth file line of `render`, which may run over several lines:

| Line | When |
|---|---|
| `nobs: device commands need a lab with containerlab nodes; <dir> is an environment with a nobs.toml and no topology` | the lab folder has a `nobs.toml`, and neither a `nobs_project.yml` nor a topology file |
| `nobs: topology file not found: <path>` | the lab folder has no topology file |
| `nobs: cannot read topology file: <path>: <error>` | nobs cannot read the topology file, or it is not a topology |
| `nobs: the shell needs a terminal` | the input of `nobs device shell` is not a terminal |
| `nobs: ssh <name>: not a node of <topology path>` | the topology file has no node with this name |
| `nobs: ssh <name>: no driver for the kind <kind> yet` | the node's kind has no driver |
| `nobs: ssh <name>: set NETWORK_AGENT_USER and NETWORK_AGENT_PASSWORD in the lab's .env file or in the shell` | the user or the password is missing, empty or only spaces |
| `nobs: ssh <name>: cannot reach <container>: <reason>` | the connection fails, for example because the lab does not run; the reason is the system's text |
| `nobs: ssh <name>: no answer in 10 seconds` | the device sent nothing for 10 seconds; an open shell has no time limit |
| `nobs: ssh <name>: authentication failed` | the device refused the user or the password |
| `nobs: ssh <name>: the device refused a shell` | the device refused the terminal or the shell that `nobs device shell` asked for |
| `nobs: ssh <name>: the device sent no exit status` | the device closed the connection without an exit status, or the connection was lost |
| `nobs: ssh <name>: <reason>` | any other SSH error, with the text of the SSH library |
| `nobs: render <name>: not a node of <topology path>` | the topology file has no node with this name |
| `nobs: render <name>: no template for kind <kind>: expected templates/<file>` | the lab has no template for the node's kind (see [The template and its data](#the-template-and-its-data)) |
| `nobs: render <name>: the source of truth gives no data for templates` | the source of truth is a containerlab topology file, which holds no data for templates |
| `nobs: render <name>: <file>: <error>` | nobs cannot read the source of truth file, or the source of truth cannot read a value in it; the error may run over several lines |
| `nobs: render <name>: device <name> not found in the source of truth.` | the source of truth has no entry for the node under `nodes`, or the folder has no source of truth file |
| `nobs: render <name>: templates/<file>: <error>` | the template has an error, or it names a value that the data lacks |

`nobs device check` fetches the devices of the lab one after another and compares each with its intended configuration. It takes the nodes of the topology file in their order. For each device it prints one line: the name, padded to the longest name, two spaces, and the result. nobs prints no line of a configuration.

| Result | Meaning |
|---|---|
| `in sync` | the device has every intended line |
| `<n> missing` | the device lacks n intended lines |
| `failed: <the error>` | the fetch failed; the error is a line of the table above without `nobs: ssh <name>: `, or `the device ended with exit code <n>` when the device ended its command with a code other than 0 |
| `not tried` | nobs did not log in to the device, because an earlier device refused the login or the login is not set |
| `not checked: <the reason>` | the lab has no template for the node's kind; nobs does not log in to the device |
| `no intended text: <the error>` | the template, the data or the source of truth has an error, so there is nothing to compare; nobs does not log in to the device |

The device has an intended line when one of its lines has the same words in the same order, read as the Config tab describes. nobs compares a line as it is written when it cannot read it: a quote that does not close, a quote or a backslash inside a word without quotes, a backslash inside double quotes before anything but `"` or `\`, or text right after a closing quote.

A device that does not answer does not stop the check. A refused or missing login stops it: that device says `failed: ...`, and every device after it says `not tried`.

The exit code is 0 when every device that was checked is in sync, also when none was checked. It is 1 when a device differs, failed, has an error in its intended text or was not tried, or when a file of `--save` could not be made. A usage error exits with 2.

`--save FOLDER` also writes each configuration nobs fetches, or why the fetch failed, to a file in this folder. The folder must not exist. nobs makes it private (mode 700) and writes one private file (mode 600) per device: `<name>.config` with the configuration of a device that answered, `<name>.error` with the error of a device that failed, and no file for the others. These files hold password hashes, so do not commit them. When nobs cannot make the folder, it prints `nobs: cannot make <folder>: <error>`, checks no device and exits with 1. When it cannot make the file of one device, it prints the same line for that file, goes on with the next device, and exits with 1.

The screen's `G` runs the check with `--save` and a private folder `nobs-check-<process number>` under the system's temporary folder. It reads the files and then deletes the folder. When the screen is killed hard, the folder stays, with its password hashes.

`nobs device push NAME` sends each line of the text that `nobs device render` prints for the device, without the blank lines. It is all or nothing. For SR Linux, nobs sends `enter candidate private name nobs` and `discard stay`, then the lines, then `commit now`, in one session. The candidate named `nobs` is a private copy of the configuration, apart from the one you get when you type `enter candidate private` with the same login; `discard stay` empties it first, so a push commits only its own lines, even after a push that was refused or broke. The one commit makes all the lines live together. What the device prints in the session goes to the standard output and the standard error of nobs. Do not run two pushes to one device at the same time: they share the candidate named `nobs`, so one of them can commit only a part of its lines; the fetch after each push shows it. When the device refuses a line, it takes none of them: nobs passes the device's words through, prints `nobs: push <name>: the device refused the push; its configuration is as before` and exits with 1. Before nobs sends anything, the rule of the environment decides (see [The rule](#the-rule)). When it asks first, nobs asks `push <n> lines to <name> in <lab>, over SSH? y/n` on the standard error, and only `y` is a yes. `--yes` pushes without asking. Any other answer prints `nobs: push: not done`. When the input is not a terminal and there is no `--yes`, nobs prints `push <n> lines to <name> in <lab>, over SSH`, then `nobs: needs a yes; run it in a terminal, or add --yes`. In both cases nobs sends nothing and exits with 1. When the device takes the push, nobs prints `<name>  pushed <n> lines` and fetches the device again, as `check` does for that one device, and prints its result line.

The exit code of a push:

- 0: the device took the push and is in sync.
- 1: nothing was pushed and the device is as before. This happens when:
  - the folder has a `nobs.toml` and no topology, or the lab's topology file is missing or cannot be read;
  - the name is not a node of the lab;
  - the `--save` folder cannot be made;
  - the node has no template, or its intended text has an error or no line;
  - the node's kind has no driver;
  - the login is missing;
  - the answer is not `y`, or the input is not a terminal and there is no `--yes`;
  - nobs cannot reach the device: it does not answer the connection, the login or the shell request; nobs prints `nobs: ssh <name>: cannot reach <host>: <cause>`;
  - the device refused the login or the shell;
  - the device refused the push.
- 2: a usage error.
- 3: the device took the push, or may have taken it, but nobs cannot show that it is in sync: lines are still missing after the fetch, the fetch after it failed, or the session broke after nobs started to send the lines.

In the last case nobs prints the `nobs: ssh <name>: …` line of the cause, then `nobs: push <name>: not known whether the device took the push; run nobs device check`. In the screen, when you stop a push with Ctrl-C, the run pane shows the same `not known` line, unless the run already shows `<name>  pushed <n> lines`. In a shell, Ctrl-C during a push ends nobs at once, and nobs prints no line; the shell shows exit code 130. Whether the device took the push is then not known, so run `nobs device check`. The push changes only the running configuration: nothing is saved as the startup configuration, and nobs reaches no other device.

With `--save FOLDER`, the folder must not exist, as for `check`. Before nobs asks, it checks that it can make the folder, and it leaves nothing on the disk. When the folder cannot be made, nobs prints `nobs: cannot make <folder>: <cause>`, asks nothing, sends nothing and exits with 1. nobs makes the folder only when the device took the push. Then it writes in the folder the file of the fetch after the push.

When nobs finds no lab folder, it prints the line of [Where nobs runs from](#where-nobs-runs-from) and exits with 1. A usage error, such as `nobs device run` with a node name but without the command, exits with 2.

## Sonda

Sonda makes test metrics and logs, and `sonda-server` is its HTTP server. The `nobs sonda` commands talk to a running `sonda-server`. Each command is one HTTP call, and nobs prints what the server answers.

A scenario is a YAML file that tells Sonda what to make, how fast, for how long and where to send it (the place it sends to is called the sink). The server gives each scenario it starts an ID. `load` and `list` print it, and `show`, `stats` and `delete` take it as `ID`. An event is one metric or log line that the server sends once to a sink and then confirms.

| Command | HTTP call | What it prints |
|---|---|---|
| `nobs sonda health` | `GET /health` | the reply |
| `nobs sonda ready` | `GET /ready` | the reply |
| `nobs sonda list` | `GET /scenarios` | a table with the columns `ID`, `NAME`, `STATE`, `ELAPSED` (the seconds since the scenario started, as the server gives them, such as `12.5`; on a terminal `12s`, `1m 37s` or `1h 2m`) and `DEGRADED`; only the header line when there are no scenarios; `-` for a field the server left out |
| `nobs sonda show ID` | `GET /scenarios/ID` | the reply |
| `nobs sonda stats ID` | `GET /scenarios/ID/stats` | the reply |
| `nobs sonda delete ID` | `DELETE /scenarios/ID` | the reply |
| `nobs sonda load FILE` | `POST /scenarios` | the reply |
| `nobs sonda event FILE` | `POST /events` | the reply |
| `nobs sonda metrics` | `GET /metrics` | the metrics text as the server sent it |
| `nobs sonda version` | `GET /metrics` | `sonda-server <version> <git_sha>`, read from the `sonda_server_build_info` line; `<git_sha>` is `unknown` when the server does not know it, as an older server such as 1.22.2 does |

The server address comes from `--server URL`, then the variable `SONDA_SERVER_URL` in the shell, then the same variable in the `.env` file of the environment folder (the one `-e` names, or the one nobs finds from the current folder), or of the current folder when nobs finds no environment, then `http://localhost:8080`. An empty value counts as not set, so nobs moves to the next place. The flags `--server` and `--api-key` can go before or after the command, for example `nobs sonda --server http://127.0.0.1:8085 list`.

The key comes from `--api-key KEY`, then the variable `SONDA_API_KEY` in the shell, then the same variable in the `.env` file, in the same way as the address. An empty value counts as not set here too. With a key, every call except `health` and `ready` sends it as `Authorization: Bearer <key>`. With no key, nobs sends none. nobs never writes the key anywhere.

nobs talks plain HTTP only, so an address that starts with `https://` does not work yet.

When the reply is JSON (a text format for data), nobs prints it with one field per line and the fields sorted by name. `list` prints a table instead, and an error reply prints as received.

A scenario file names its type on a line that begins with `kind:`, with nothing before it on the line. The value `runnable` means a scenario the server can run. The value `composable` means a pack, a reusable set of metric definitions that other scenario files refer to and that is not run on its own. `nobs sonda load FILE` sends a file only when it has a `kind:` line with the value `runnable`. For any other file, including a JSON file, nobs prints the reason, exits with 1, and sends nothing.

When the server answers with a status of 400 or more, nobs prints `nobs: sonda answered <status>: <body>` and exits with 1. When the server cannot be reached, or no reply comes within 10 seconds (35 seconds for `event`), nobs prints `nobs: cannot reach <url>: <error>` and exits with 1.