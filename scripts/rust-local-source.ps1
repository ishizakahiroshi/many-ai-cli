# Resolve the daily repair source without fetching, checking out, or discarding local edits.
function Resolve-RustLocalSource {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)][string]$Repo,
        [string]$Source,
        [string]$Branch = 'develop',
        [switch]$RemoteCandidate
    )

    if ($Source) {
        if (-not (Test-Path -LiteralPath (Join-Path $Source 'rust\Cargo.toml') -PathType Leaf)) {
            throw "-Source に rust\Cargo.toml がありません: $Source"
        }
        return (Resolve-Path -LiteralPath $Source).Path
    }
    # Remote candidate selection is an explicit operation, never the daily default.
    if ($RemoteCandidate) { return $null }

    $records = @(& git -C $Repo -c core.quotePath=false worktree list --porcelain)
    if ($LASTEXITCODE -ne 0) { throw 'Rust修正元のGit worktree一覧を取得できませんでした。' }
    # The project can sit below the repository's top (ops keeps it in projects/<name>).
    # Find where it sits in the worktree that holds this script, and look at the same
    # place in the worktree of $Branch (2026-12-16: from ops the root was checked and
    # the daily build source was never found).
    $repoFull = [IO.Path]::GetFullPath($Repo).TrimEnd('\', '/')
    $relative = ''
    $longest = -1
    foreach ($line in $records) {
        if (-not $line.StartsWith('worktree ')) { continue }
        $root = [IO.Path]::GetFullPath($line.Substring(9)).TrimEnd('\', '/')
        $inside = $repoFull -eq $root -or
            $repoFull.StartsWith($root + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)
        if ($inside -and $root.Length -gt $longest) {
            $longest = $root.Length
            $relative = $repoFull.Substring($root.Length).TrimStart('\', '/')
        }
    }
    $path = $null
    foreach ($line in $records) {
        if ($line.StartsWith('worktree ')) { $path = $line.Substring(9) }
        elseif ($line -eq "branch refs/heads/$Branch") {
            $project = if ($path -and $relative) { Join-Path $path $relative } else { $path }
            if (-not $project -or -not (Test-Path -LiteralPath (Join-Path $project 'rust\Cargo.toml') -PathType Leaf)) {
                throw "Rust修正元に rust\Cargo.toml がありません: $project"
            }
            return (Resolve-Path -LiteralPath $project).Path
        }
    }
    throw "Rust修正元のブランチ $Branch が手元のworktreeにありません。修正元を開くか -Source で指定してください。旧コピーを自動ビルドしません。"
}
