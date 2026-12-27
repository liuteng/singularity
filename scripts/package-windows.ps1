[CmdletBinding()]
param([switch]$TestWindow)

$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Build on Windows x64 with the MSVC toolchain.' }
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
$stage = Join-Path ([IO.Path]::GetTempPath()) ("singularity-" + [guid]::NewGuid())
try {
    $null = New-Item -ItemType Directory -Path $stage
    & "$PSScriptRoot\verify-windows.ps1" -BuildOnly
    $metadata = cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Cannot resolve Cargo output directory.' }
    $exe = Join-Path $metadata.target_directory 'x86_64-pc-windows-msvc\release\singularity-desktop.exe'
    $version = python scripts/release.py version
    if ($LASTEXITCODE) { throw 'Cannot read workspace version.' }
    python scripts/release.py windows --exe $exe --directory $stage
    if ($LASTEXITCODE) { throw 'ZIP validation failed.' }

    $name = "Singularity-v$version-Windows-x64.zip"
    $zip = Join-Path $stage $name
    $extracted = Join-Path $stage 'extracted'
    Expand-Archive -LiteralPath $zip -DestinationPath $extracted
    $program = Join-Path $extracted 'Singularity.exe'
    # GPUI loads icon group 1. Check both sizes on the actual extracted executable.
    if (-not ('SingularityIconCheck' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class SingularityIconCheck {
    const uint LOAD_LIBRARY_AS_DATAFILE = 0x2, LOAD_LIBRARY_AS_IMAGE_RESOURCE = 0x20;
    const uint IMAGE_ICON = 1;
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true, ExactSpelling = true)]
    static extern IntPtr LoadLibraryExW(string file, IntPtr reserved, uint flags);
    [DllImport("kernel32.dll")]
    static extern bool FreeLibrary(IntPtr module);
    [DllImport("user32.dll", SetLastError = true, ExactSpelling = true)]
    static extern IntPtr LoadImageW(IntPtr module, IntPtr name, uint type, int cx, int cy, uint flags);
    [DllImport("user32.dll")]
    static extern bool DestroyIcon(IntPtr icon);

    public static void Verify(string file) {
        // Map resources only. Load the same numeric icon ID as GPUI.
        IntPtr module = LoadLibraryExW(file, IntPtr.Zero, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE);
        if (module == IntPtr.Zero)
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error(), "Cannot map " + file);
        try {
            foreach (int size in new[] { 16, 32 }) {
                IntPtr icon = LoadImageW(module, new IntPtr(1), IMAGE_ICON, size, size, 0);
                if (icon == IntPtr.Zero)
                    throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error(),
                        "Cannot load icon resource 1 at " + size + "px");
                DestroyIcon(icon);
            }
        } finally {
            FreeLibrary(module);
        }
    }
}
'@
    }
    [SingularityIconCheck]::Verify($program)
    $log = Join-Path $stage 'version.txt'
    $probe = Start-Process -FilePath $program -WorkingDirectory $extracted -ArgumentList '--version' -RedirectStandardOutput $log -PassThru
    if (!$probe.WaitForExit(30000)) { $probe.Kill(); throw 'Extracted executable did not exit.' }
    $probe.WaitForExit()
    if ($probe.ExitCode -ne 0 -or (Get-Content -LiteralPath $log -Raw).Trim() -ne "Singularity $version") {
        throw 'Extracted Windows executable failed its version check.'
    }
    if ($TestWindow) { & "$extracted\verify-windows.ps1" -Executable $program }
    $dest = Join-Path $root 'target\dist'
    $null = New-Item -ItemType Directory -Force -Path $dest
    Move-Item -LiteralPath $zip -Destination (Join-Path $dest $name) -Force
    Write-Output "Verified $name"
} finally {
    Pop-Location
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
