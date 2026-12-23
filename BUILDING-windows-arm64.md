# Building S4RS on Windows ARM64 (Snapdragon X)

## 1. Requirements
- Windows 11 on ARM64.
- Your own copy of *The Settlers IV - History Edition* (Ubisoft Connect). `S4_Main.exe` must have the SHA-256
  `3b561269fb7ce4c281959f8f0db691cebf7cd36a04ad3594461b94290c5d3816`.
  The original game and Ubisoft Connect run under emulation; S4RS only reads the files.
- About 15 GB of free disk space for the tools and the `target` folders (a rough estimate).

## 2. Install the tools (PowerShell, once)

```powershell
winget install -e --id Git.Git
winget install -e --id Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --add Microsoft.VisualStudio.Component.VC.Tools.ARM64 --add Microsoft.VisualStudio.Component.Windows11SDK.26100"
winget install -e --id Rustlang.Rustup
```

Open a new PowerShell window, then:

```powershell
rustup default stable-aarch64-pc-windows-msvc
rustup update
rustc -vV
```

The output must show `host: aarch64-pc-windows-msvc` and version 1.99 or later.
An `x86_64` host would produce an x64 build that runs under emulation.

NASM, CMake and a separate clang are not needed. The bundled Lua is compiled with MSVC.

## 3. Get the source and run

```powershell
git clone https://github.com/PaweX/resettlers4.git
cd resettlers4
cargo run --release --locked -p s4-game
```

The first build takes a few minutes. If the game does not find its data:

```powershell
$env:S4_DIR = "C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\games\thesettlers4"
```

A single map directly: `cargo run --release --locked -p s4-game -- --map Campaign/roman02`

The Asset Studio (a separate workspace):

```powershell
cd studio
cargo run --release --locked
cd ..
```

## 4. Distribution packages

```powershell
winget install -e --id JRSoftware.InnoSetup --scope user
powershell -ExecutionPolicy Bypass -File tools\package\windows.ps1
```

The architecture is detected automatically. `-Arch arm64` or `-Arch x64` forces it; building x64
on ARM also needs `rustup target add x86_64-pc-windows-msvc`. The results are in `target\package`:

- `S4RS-Setup-<version>-arm64.exe`
- `S4RS-Windows-arm64-<version>.zip`
- `S4RS-Asset-Studio-Windows-arm64-<version>.zip`

## 5. Tests

```powershell
cargo test --release --locked -p s4-formats -p s4-script -p s4-mapgen   # no game data needed
$env:S4_DIR = "...\thesettlers4"
cargo test --release --locked --workspace --no-fail-fast                 # all tests
```

## 6. Troubleshooting

| Symptom | What to do |
| --- | --- |
| `link.exe not found`, or Lua fails to compile | The MSVC ARM64 component or the Windows SDK is missing (step 2). |
| `requires rustc 1.99`, or errors about unstable features | `rustup update` |
| Black screen, artifacts or a crash at startup | `$env:WGPU_BACKEND = "dx12"` (or `"vulkan"`) and update the Adreno driver. |
| No videos | `winget install Gyan.FFmpeg` (the x64 build runs under emulation). |

## 7. Not verified yet
- The ARM64 build has not been run on real hardware.
- Network games between ARM64 and x64 (lockstep) need testing for desyncs.
