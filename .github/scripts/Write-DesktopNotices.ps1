
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string] $Target,

    [Parameter(Mandatory)]
    [string] $Destination
)

$ErrorActionPreference = 'Stop'
$metadataJson = cargo metadata --locked --offline --format-version 1 --filter-platform $Target
if ($LASTEXITCODE) { throw 'Could not read the locked Rust dependency metadata.' }
$metadata = $metadataJson | ConvertFrom-Json
$resolved = @{}
foreach ($node in $metadata.resolve.nodes) { $resolved[$node.id] = $true }

& {
    'Third-party Rust dependencies and notices'
    foreach ($package in ($metadata.packages | Where-Object {
        $_.source -and $resolved.ContainsKey($_.id)
    } | Sort-Object name,version)) {
        ''
        "=== $($package.name) $($package.version) [$($package.license)] ==="
        $directory = Split-Path -Parent $package.manifest_path
        $notices = @(Get-ChildItem -LiteralPath $directory -Recurse -File | Where-Object {
            $_.Name -match '(^|[._-])(license|licence|copying|notice|ofl|ufl)($|[._-])'
        } | Sort-Object FullName | ForEach-Object FullName)
        if ($package.license_file) { $notices += Join-Path $directory $package.license_file }
        foreach ($file in ($notices | Select-Object -Unique)) {
            ''
            [IO.Path]::GetRelativePath($directory, $file)
            Get-Content -LiteralPath $file -Raw
        }
    }
} | Set-Content -LiteralPath $Destination -Encoding utf8
