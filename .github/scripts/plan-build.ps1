[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidateSet('windows.yml', 'android.yml')]
    [string] $Workflow
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_EVENT_NAME -eq 'pull_request') {
    $json = gh api --paginate --slurp "repos/$env:GITHUB_REPOSITORY/pulls/$env:PR_NUMBER/files?per_page=100"
    if ($LASTEXITCODE) { throw 'Could not read the pull request file list.' }
    $files = $json | ConvertFrom-Json -NoEnumerate
    $paths = @(
        foreach ($page in $files) {
            foreach ($file in $page) {
                $file.filename
                if ($file.previous_filename) { $file.previous_filename }
            }
        }
    )

    $component = if ($Workflow -eq 'windows.yml') { 'desktop' } else { 'android' }
    $workflowFiles = @(".github/workflows/$Workflow", '.github/scripts/plan-build.ps1', '.gitattributes', 'LICENSE')
    if ($Workflow -eq 'windows.yml') {
        $workflowFiles += '.github/scripts/Write-DesktopNotices.ps1'
    }
    $relevant = $paths | Where-Object {
        $_ -cnotmatch '(^|/)docs/|\.md$' -and (
            $_ -cmatch "^($component|shared|schemas|manifests|build-config)/" -or
            $_ -cmatch '^(manifest|schema)[^/]*\.json$' -or
            $_ -cin $workflowFiles
        )
    }
    # The API caps the changed-file list. Build conservatively if it is incomplete.
    $fileCount = ($files | ForEach-Object { $_.Count } | Measure-Object -Sum).Sum
    $changed = [bool] $relevant -or $fileCount -ge 3000
} else {
    $changed = $true
}

$rust = $changed -and (Test-Path desktop/native/Cargo.toml -PathType Leaf)
$python = $changed -and (Test-Path desktop/pyproject.toml -PathType Leaf)
$android = $changed -and (Test-Path android/build.gradle.kts -PathType Leaf)
"rust=$($rust.ToString().ToLowerInvariant())" >> $env:GITHUB_OUTPUT
"python=$($python.ToString().ToLowerInvariant())" >> $env:GITHUB_OUTPUT
"android=$($android.ToString().ToLowerInvariant())" >> $env:GITHUB_OUTPUT
