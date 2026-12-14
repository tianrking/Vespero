$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    go run ./build
    if ($LASTEXITCODE) { throw 'Build failed' }
} finally {
    Pop-Location
}
