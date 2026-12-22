# Lux 0.4 Windows memory and security review

Run PowerShell from the repository root as your normal desktop user. The scripts need no administrator privileges. The review covers the Rust workspace and its integration with the installed runtime. An advisory scan cannot certify WebView2, its browser sandbox or site code.

## 1. Measure the whole application

```powershell
Get-Process lux | Select-Object Id,Path,StartTime
.\profile-lux-ram.ps1
$log = Join-Path $PWD ("lux-ram-{0}.csv" -f (Get-Date -Format yyyyMMdd-HHmmss))
.\profile-lux-ram.ps1 -ProcessName lux -LoopSeconds 5 -DurationSeconds 600 -CsvPath $log
```

Launch `target\release\lux.exe` first. Use `-RootProcessId 1234` with the actual host PID to isolate one instance. Without that switch all matching hosts are included. Without a duration the loop runs until Ctrl+C or host exit. Each sample is appended immediately. The profiler traverses descendants through intermediaries but charges only the host and msedgewebview2 processes. It logs role names, never command lines, URLs or arguments. Inaccessible command lines become unknown. Unreadable or exited processes can cause partial totals.

### Read the counters

The CSV labels use MB, with 1 MB = 1,048,576 bytes. Filter by one Scope at a time. Summing Process, Role and Total together triple-counts the same data.

- **WorkingSet64MB** counts resident pages mapped into each process, including shared pages. Adding across processes can count the same page several times. [Microsoft working set reference](https://learn.microsoft.com/en-us/dotnet/api/system.diagnostics.process.workingset64)
- **PrivateMemorySize64MB** measures private committed bytes, some of which may be paged out. Use this for retained allocation trends. [Microsoft private memory reference](https://learn.microsoft.com/en-us/dotnet/api/system.diagnostics.process.privatememorysize64)
- **PrivateResidentMB** is the private working set from Windows performance counters. It excludes shared pages and is blank when incomplete. Counters and process snapshots are sampled at slightly different instants. Dedicated GPU memory is separate.
- A single exact physical RAM charge requires a policy for shared pages. These counters do not supply a deduplicated total. A reused browser process can serve multiple hosts, and a process outside the sampled ancestry will be missed. For cross-checks, compare the PID set with WebView2 Environment8 GetProcessInfos for **each** user data folder. [WebView2 process model](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/process-model)

### Historical 0.3 baseline

For the paired 0.3 and 0.4 comparison see [the latest measurements](verification/STRESS.md).

Four snapshots from one fresh, isolated profile in [ram-sample.csv](ram-sample.csv). No external pages were loaded. Two new tabs were added, then closed. The final sample was about 40 seconds after closing them.

| Phase | Processes | Renderers | Working set sum | Private commit | Private resident | Host private |
|---|---:|---:|---:|---:|---:|---:|
| Initial | 13 | 2 | 644.5 | 344.6 | 145.3 | 11.47 |
| Three tabs | 15 | 4 | 746.6 | 416.1 | 170.2 | 11.50 |
| Back to one tab | 13 | 2 | 687.0 | 391.5 | 153.8 | 11.52 |
| Settled | 13 | 2 | 677.1 | 373.6 | 148.0 | 11.42 |

Private commit remained 29.0 MB above the first sample. GPU processes accounted for 24.9 MB of that change. Host private bytes fell slightly and renderer count recovered. This single cycle cannot establish a leak. The two browser and two GPU processes are consistent with the separate Toolbar and Web environments.

### Ten-minute repeatable stress test

1. Use one release instance, one profile and one blank home tab. Warm it for 60 seconds before starting the monitor. Keep the same window size and visibility throughout.
2. Run five two-minute cycles. Within each cycle, open ten tabs with the same fixed local test page during seconds 0–30, leave them loaded until second 50, close all ten by second 60 and leave the original tab idle through second 120. Keep downloaded files and user accounts out of this baseline.
3. Repeat with downloads and then video in separate runs. Use an equally long idle control. Compare the final three idle samples of each cycle, accounting for missed samples and the actual close times. Record whether renderer count returns to baseline.

```powershell
$rows = Import-Csv -LiteralPath $log
$rows | Where-Object Scope -eq Total | Format-Table TimestampUtc,Count,PrivateMemorySize64MB,PrivateResidentMB,Unreadable
$start = [datetimeoffset]::Parse($rows[0].TimestampUtc)
$rows | Where-Object { $_.Scope -eq 'Role' -and $_.Role -in 'host','renderer','gpu','browser','network' } |
  Group-Object Role | ForEach-Object {
    $role = $_.Name
    $_.Group | Group-Object { [math]::Floor((([datetimeoffset]::Parse($_.TimestampUtc) - $start).TotalSeconds)/120) } |
      ForEach-Object {
        $tail = @($_.Group | Select-Object -Last 3)
        [pscustomobject]@{Role=$role; Cycle=1+[int]$_.Name; Samples=$tail.Count; EndCount=$tail[-1].Count;
          PrivateMB=[math]::Round(($tail | Measure-Object PrivateMemorySize64MB -Average).Average,2)}
      }
  } | Format-Table
```

Investigate repeated increases in settled values across three or more cycles that reproduce beyond idle drift. Exclude samples with Unreadable above zero. If host bytes climb while renderers recover, compare host heap snapshots and live COM references. If renderers persist, inspect tab ownership and controller shutdown first. For GPU-only growth, compare video and blank-tab controls. Use [VMMap](https://learn.microsoft.com/en-us/sysinternals/downloads/vmmap) to separate heap, private data, mapped files and images. A high watermark alone does not demonstrate a leak.

## 2. Run the defensive checks

```powershell
.\setup-lux-audit.ps1
.\audit-lux.ps1
.\audit-lux.ps1 -IncludeLicenses
```

Setup is already complete locally. It verifies upstream Windows x64 release digests and installs the pinned binaries under target\audit-tools. Re-run setup after cargo clean. The runner temporarily prepends this folder to its own PATH and restores it on exit. Use a trusted checkout. It requires Cargo, Git and ripgrep. Review matches manually. Nonzero scanner exits or missing tools fail the run.

Individual commands from the repo root, after setup, in a disposable PowerShell session:

```powershell
$env:Path = "$(Resolve-Path .\target\audit-tools);$env:Path"
cargo audit --deny unmaintained
cargo deny --locked check advisories bans sources
cargo deny --locked check licenses
gitleaks git --redact=100 --log-opts="--all" .
gitleaks dir --redact=100 --config gitleaks-source.toml .
rg -n -g '*.rs' '\bunsafe\b|\*(mut|const)\b|transmute|mem::forget|ManuallyDrop|from_raw|into_raw|assume_init|extern "system"' .
rg -ni -g '*.rs' -g '*.manifest' 'Command\s*::\s*new|ShellExecute|CreateProcess|runas|powershell|cmd\.exe|LoadLibrary|AdjustTokenPrivileges|requireAdministrator' .
rg -n -g '*.rs' '\.(join|push|canonicalize|with_file_name)\(|PathBuf::from|fs::(write|rename)|ResultFilePath|DownloadStarting' .
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --locked
```

[Cargo Audit](https://github.com/rustsec/rustsec/tree/main/cargo-audit) checked 332 dependencies. No reported advisory or unmaintained failure. [Cargo Deny](https://embarkstudios.github.io/cargo-deny/cli/check.html) passed advisories, bans and sources with duplicate-version warnings. The workspace packages now declare licenses: MIT for Lux code, plus CC BY-SA 3.0 for the lists bundled in lux-filter. **Dependency license policy remains unresolved.** There is no deny.toml license allowlist, so the license check still fails. Review dependency licenses before distributing binaries. Do not blanket-allow warnings to turn the build green.

[Gitleaks](https://github.com/gitleaks/gitleaks) reported no matches in reachable local Git history or in the source directory scan excluding root target. A separate unrestricted directory run found 48 matches under generated target files, including WebView2 profile state, a tool README and compiled metadata. Treat profile files as sensitive and keep them out of source control and model prompts. Scans are heuristic. Unfetched refs, deleted unreachable objects and binary diffs may escape coverage. If a real credential is identified, revoke or rotate it first. Keep reports local and redacted.

## 3. WebView2 review checklist

References: [Microsoft WebView2 security guidance](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/security), [controller Close](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2controller#close), [user data folders](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/user-data-folder).

- [ ] **IPC and host objects.** In crates/desktop/src/main.rs compare page(), toolbar construction and Browser::handle. Only the embedded toolbar accepts commands. ipc.rs checks the exact about:blank source plus a per-controller random capability, first-message handshake and increasing sequence number. The parser limits command bytes to 8192, restricts operations and validates indices. Check these invariants after Wry upgrades. The nonce CSP forbids frames and unapproved inline scripts. Only the initial embedded document may navigate. An about:blank string alone is insufficient proof. Keep HostObject, arbitrary JS evaluation, shell access and arbitrary filesystem paths out of web content. Verify no remote subframes or scripts can enter the toolbar and preserve its CSP. Test that an ordinary page cannot trigger a toolbar command.
- [ ] **Navigation and downloads.** In crates/core/src/lib.rs check web_url and resolve. In main.rs and native.rs check redirects, new windows, context links and external URI dispatch. HTTP(S) without embedded credentials is the intended boundary. Test file, javascript, data, custom protocols and malformed input. WebView2 chooses the current download destination. Keep its file prompts and safety checks. If adding a custom destination, accept only a basename, reject absolute, drive, UNC, parent, device and alternate-stream names, verify final directory containment including reparse points, create without overwriting and never auto-execute.
- [ ] **Privileges and COM safety.** Run as a standard user with an asInvoker manifest. Check build scripts, shell helpers, DLL paths and any elevation verbs. No host shell-launch or explicit elevation call was found in the Rust source scan. In native.rs review all unsafe regions. Keep references on the owning STA, handle every HRESULT, consume successful COM strings exactly once with the matching allocator, and avoid panics or active RefCell borrows across reentrant calls. Check every pointer’s owner and lifetime. Keep the WebView2 sandbox enabled.
- [ ] **Isolation.** main.rs selects %LOCALAPPDATA%\Lux\Web and Toolbar. All content tabs intentionally share Web. These are not independent user workspaces. Before adding workspaces, give each an opaque profile identifier, separate data root and separate bookmark, filter and download state. Set a test cookie plus localStorage and IndexedDB markers in A, verify absence in B at the same origin, then reverse roles and restart. Include cache and service-worker state.
- [ ] **Debug exposure.** The toolbar and content explicitly disable DevTools. Content also disables WebView2 web messages. Check WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS, runtime policies, debug features and any MCP server. Never enable remote debugging on a public interface. Prefer no debugging listener in release. For development keep it on loopback with access controls. Use the listener check below without printing raw arguments.
- [ ] **Tab teardown.** In main.rs each Page owns native::Hooks before its Wry WebView. Check registration rollback, reverse teardown and per-menu cleanup whenever adding handlers. Hooks sets its closing flag before calling the removal functions and continues on errors. Wry 0.58.2 calls controller.Close() during drop. Keep the STA alive through teardown. Transfers keeps active COM operations and archives up to 64 bounded metadata records. Check that closing a tab during an active transfer behaves correctly for your runtime.
- [ ] **Network and privacy.** In native.rs inspect ResourceContext, source URI, method, SetResponse and failures. On URL parsing and filter evaluation errors Lux reports a generic notice and attempts a local 503 response. If WebView2 itself cannot create or set that response, the callback returns the error. This is not a guaranteed network kill switch. Verify actual allow/block outcomes with a local fixture. No raw URLs, headers, tokens or page bodies in logs. Keep WebResourceRequested free of disk and network I/O. Audit updates.rs for fixed HTTPS endpoints, no redirects, response bounds, rollback rejection and atomic replacement. The updater discloses a connection to easylist.to. Subscription contents are never executed as scripts. Recheck youtube.js origin restrictions, normal playback and CPU cost on every change.

```powershell
$ids = Import-Csv $log | Where-Object Scope -eq Process | Select-Object -ExpandProperty PID -Unique
Get-NetTCPConnection -State Listen | Where-Object { [string]$_.OwningProcess -in $ids } |
  Select-Object LocalAddress,LocalPort,OwningProcess
rg -n 'add_|remove_|WebMessageReceived|HostObject|with_ipc|with_navigation|WebContext|devtools|remote-debugging|WebResourceRequested|\.Close\(' crates/desktop/src
```

Check live PIDs against a fresh sample to avoid PID reuse. Never publish raw browser command lines, private URLs, cookies, tokens, or profile contents.
