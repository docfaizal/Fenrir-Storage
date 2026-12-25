[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidatePattern('^[0-9a-f]{40}$')]
    [string] $Commit,

    [Parameter(Mandatory)]
    [ValidateSet('windows.yml', 'android.yml')]
    [string] $Workflow,

    [string] $Repository,

    [long] $RunId,

    [string] $OutputRoot = (Join-Path (Get-Location) 'Artifacts')
)

$ErrorActionPreference = 'Stop'
if (-not $Repository) {
    $repoJson = gh repo view --json nameWithOwner
    if ($LASTEXITCODE) { throw 'Could not identify the GitHub repository.' }
    $Repository = ($repoJson | ConvertFrom-Json).nameWithOwner
}
if ($Repository -notmatch '^[\w.-]+/[\w.-]+$' -or $Repository.Split('/')[-1] -in '.', '..') {
    throw 'Pass a GitHub repository in owner/name format.'
}

$runJson = gh run list -R $Repository --workflow $Workflow --commit $Commit --limit 30 --json databaseId,headSha
if ($LASTEXITCODE) { throw "Could not list $Workflow runs for $Commit." }
$runs = @($runJson | ConvertFrom-Json)
$matches = @($runs | Where-Object { $_.headSha -ceq $Commit -and (-not $RunId -or $_.databaseId -eq $RunId) })
if (-not $matches.Count) {
    throw "No matching $Workflow run for $Commit. A path-filtered push may have skipped it."
}
if ($matches.Count -gt 1) {
    throw "More than one run matches $Commit. Specify -RunId from: $($matches.databaseId -join ', ')."
}
$RunId = $matches[0].databaseId

gh run watch $RunId -R $Repository --exit-status --interval 10
$runData = gh run view $RunId -R $Repository --json headSha,status,conclusion,attempt,url,jobs
if ($LASTEXITCODE) { throw "Could not read run $RunId." }
$run = $runData | ConvertFrom-Json
if ($run.headSha -cne $Commit -or $run.status -ne 'completed') {
    throw "Run $RunId is not a completed run for $Commit."
}

$repoName = $Repository.Split('/')[-1]
$suffix = Join-Path (Join-Path $repoName $Commit) "$RunId-$($run.attempt)"
$logs = Join-Path (Join-Path $OutputRoot 'Logs') $suffix
New-Item -ItemType Directory -Force $logs | Out-Null
$runData | Set-Content -LiteralPath (Join-Path $logs 'run.json') -Encoding utf8
$timings = foreach ($job in $run.jobs) {
    if ($job.startedAt -and $job.completedAt -and $job.conclusion -ne 'skipped') {
        [pscustomobject]@{
            Job = $job.name
            Step = '(total job)'
            Result = $job.conclusion
            Seconds = ([datetimeoffset] $job.completedAt - [datetimeoffset] $job.startedAt).TotalSeconds
        }
    }
    foreach ($step in $job.steps) {
        if ($step.startedAt -and $step.completedAt -and $step.conclusion -ne 'skipped') {
            [pscustomobject]@{
                Job = $job.name
                Step = $step.name
                Result = $step.conclusion
                Seconds = ([datetimeoffset] $step.completedAt - [datetimeoffset] $step.startedAt).TotalSeconds
            }
        }
    }
}
$timings | Export-Csv -LiteralPath (Join-Path $logs 'timings.csv') -NoTypeInformation -Encoding utf8
if ($run.conclusion -ne 'success') {
    gh run view $RunId -R $Repository --attempt $run.attempt --log-failed |
        Set-Content -LiteralPath (Join-Path $logs 'failed.log') -Encoding utf8
    if ($LASTEXITCODE) { throw "Run $RunId concluded $($run.conclusion) and its failed-step log was unavailable." }
    throw "Run $RunId concluded $($run.conclusion). See $logs."
}

$artifactJson = gh api --paginate --slurp "repos/$Repository/actions/runs/$RunId/artifacts?per_page=100"
if ($LASTEXITCODE) { throw "Could not list artifacts for run $RunId." }
$pages = $artifactJson | ConvertFrom-Json -NoEnumerate
$buildDir = if ($Workflow -eq 'windows.yml') { 'Windows' } else { 'Android' }
$downloadCount = 0
foreach ($page in $pages) {
    foreach ($artifact in $page.artifacts) {
        if ($artifact.expired -or -not $artifact.name.EndsWith("-$Commit", [StringComparison]::Ordinal)) { continue }
        # Reruns may retain artifacts from earlier attempts. The successful upload step
        # must be in the current attempt, and the artifact must have been created after it started.
        $report = $artifact.name.StartsWith('Build-Test-Reports-', [StringComparison]::Ordinal)
        $upload = if ($report -and $Workflow -eq 'windows.yml') {
            'Upload Windows test reports'
        } elseif ($report) {
            'Upload Android test, lint and timing reports'
        } elseif ($artifact.name.StartsWith('Python-CLI-Wheel-', [StringComparison]::Ordinal)) {
            'Upload Python wheel'
        } elseif ($Workflow -eq 'windows.yml') {
            'Upload portable Windows build'
        } else {
            'Upload APK'
        }
        $step = $run.jobs.steps | Where-Object { $_.name -eq $upload -and $_.conclusion -eq 'success' }
        if (-not $step -or [datetimeoffset] $artifact.created_at -lt [datetimeoffset] $step.startedAt) { continue }
        $folder = if ($report) { $logs } else { Join-Path (Join-Path $OutputRoot $buildDir) $suffix }
        if ($artifact.name -notmatch '^[a-zA-Z0-9._-]+$') { throw 'Unexpected artifact name.' }
        $destination = Join-Path $folder $artifact.name
        gh run download $RunId -R $Repository --name $artifact.name --dir $destination
        if ($LASTEXITCODE) { throw "Download failed for $($artifact.name)." }
        $downloadCount++
        Write-Output $destination
    }
}
if (-not $downloadCount) { Write-Output "No artifacts were produced in this attempt. Run data: $logs" }
