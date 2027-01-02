#Requires -Version 7
<#
.SYNOPSIS
Puts together what Crontray needs on Windows and compiles the setup program.

.DESCRIPTION
Expects the release program to be built. Fails when a library that is used is
neither packed nor part of Windows.
#>
param(
    [Parameter(Mandatory)] [string] $Program,
    # Where GTK is unpacked.
    [Parameter(Mandatory)] [string] $Gtk,
    [Parameter(Mandatory)] [string] $Output,
    # ISCC.exe. Without it only the files are put together.
    [string] $Compiler
)

$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$version = (Select-String -Path "$here\..\..\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
$files = Join-Path $Output 'crontray'
if (Test-Path $files) { Remove-Item -Recurse -Force $files }
New-Item -ItemType Directory $files | Out-Null

Copy-Item $Program "$files\crontray.exe"
$libraries = Get-Content "$here\gtk-libraries.txt"
$libraries | ForEach-Object { Copy-Item "$Gtk\bin\$_" $files }

# GTK reads its settings from here.
$schemas = New-Item -ItemType Directory "$files\share\glib-2.0\schemas"
Copy-Item "$Gtk\share\glib-2.0\schemas\gschemas.compiled" $schemas

# The license of each library, which has to come with it.
$licenses = New-Item -ItemType Directory "$files\licenses"
$projects = 'cairo', 'expat', 'fontconfig', 'freetype', 'fribidi', 'gdk-pixbuf', 'gettext', 'glib',
    'graphene', 'gtk4', 'harfbuzz', 'libepoxy', 'libffi', 'libjpeg-turbo', 'libpng', 'pango',
    'pcre2', 'pixman', 'tiff', 'win-iconv', 'zlib'
foreach ($project in $projects) {
    $texts = Get-ChildItem -Recurse -File -ErrorAction SilentlyContinue `
        "$Gtk\share\licenses\$project", "$Gtk\share\doc\$project", "$here\licenses\$project" |
        Where-Object { $_.Name -match '^(COPYING|LICEN[CS]E|README\.ijg|.*GPL.*\.txt|FTL)' }
    if (-not $texts -and $project -eq 'zlib') {
        $texts = Get-Item "$Gtk\share\doc\zlib\README"
    }
    if (-not $texts) { throw "no license text of $project" }
    $place = New-Item -ItemType Directory "$licenses\$project"
    $texts | ForEach-Object { Copy-Item $_.FullName $place -Force }
}
Copy-Item "$here\third-party.txt" $licenses

# And of each crate in the program.
$metadata = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc `
    --manifest-path "$here\..\..\Cargo.toml" | ConvertFrom-Json
if ($LASTEXITCODE) { throw 'the crates cannot be listed' }
$metadata.packages | Where-Object source | Sort-Object name, version | ForEach-Object {
    "==== $($_.name) $($_.version) ($($_.license)) $($_.repository)"
    Get-ChildItem -File (Split-Path $_.manifest_path) |
        Where-Object Name -Match '^(COPYING|LICEN[CS]E|COPYRIGHT|NOTICE|UNLICENSE)' |
        ForEach-Object { ''; Get-Content -Raw $_.FullName }
    ''
} | Set-Content "$licenses\rust-crates.txt"

# The run-time library of the compiler, next to the program, so that nothing has
# to be installed first.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$studio = & $vswhere -latest -products * -property installationPath
$runtime = Get-ChildItem "$studio\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" | Sort-Object FullName |
    Select-Object -Last 1
$dumpbin = Get-ChildItem "$studio\VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe" |
    Sort-Object FullName | Select-Object -Last 1
if (-not $runtime -or -not $dumpbin) { throw 'the C++ tools of Visual Studio are missing' }

$waiting = [Collections.Generic.Queue[string]]::new()
Get-ChildItem $files -File | Where-Object Extension -In '.exe', '.dll' |
    ForEach-Object { $waiting.Enqueue($_.FullName) }
while ($waiting.Count -gt 0) {
    $file = $waiting.Dequeue()
    $needed = & $dumpbin /nologo /dependents $file |
        Select-String '^\s+(\S+\.dll)$' | ForEach-Object { $_.Matches[0].Groups[1].Value }
    foreach ($name in $needed) {
        if (Test-Path "$files\$name") { continue }
        if (Test-Path "$runtime\$name") {
            Copy-Item "$runtime\$name" $files
            $waiting.Enqueue("$files\$name")
        } elseif ($name -notlike 'api-ms-*' -and $name -notlike 'ext-ms-*' -and
            -not (Test-Path "$env:SystemRoot\System32\$name")) {
            throw "$(Split-Path -Leaf $file) needs $name, which is not packed"
        }
    }
}

if ($Compiler) {
    & $Compiler /Qp "/DVersion=$version" "/DFiles=$files" "/DOutput=$Output" "$here\crontray.iss"
    if ($LASTEXITCODE) { throw "the compiler ended with $LASTEXITCODE" }
    Get-Item "$Output\Crontray-$version-x64-setup.exe"
}
