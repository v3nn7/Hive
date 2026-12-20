param([Parameter(Mandatory)][ValidateSet('app', 'setup')][string]$Stage)
$ErrorActionPreference = 'Stop'
if (!$env:CERTUM_EMAIL -or !$env:CERTUM_OTP) { throw 'Missing Certum environment secrets' }

$patterns = if ($Stage -eq 'app') { @('native/target/Hive-win32-x64/hive.exe', 'native/target/Hive-win32-x64/resources/app/updater/hive-updater.exe') }
           else { @('release/x64/HiveUserSetup-x64-*.exe') }
$files = @($patterns | ForEach-Object { Get-Item $_ })
if ($files.Count -ne $patterns.Count) { throw "Expected $($patterns.Count) x64 $Stage binaries" }

# Keep the cached signing session local to this step.
$env:XDG_RUNTIME_DIR = Join-Path $env:RUNNER_TEMP (New-Guid).ToString()
try {
    foreach ($file in $files) {
        & ./signer/ssign.exe --name Hive $file.FullName
        if ($LASTEXITCODE -ne 0) { throw "Signing failed for $($file.FullName)" }
        $signature = Get-AuthenticodeSignature -LiteralPath $file.FullName
        if ($signature.Status -ne 'Valid' -or !$signature.TimeStamperCertificate) {
            throw "Invalid or missing timestamped signature for $($file.FullName) ($($signature.Status))"
        }
        # SHA-256 of the public DER certificate. Update on renewal.
        if ($signature.SignerCertificate.GetCertHashString([System.Security.Cryptography.HashAlgorithmName]::SHA256) -ne '90D130BA4B51EDDE66FDDC971B92D3D2A5563585CFB5352F2849CAB868F3F5A1') {
            throw "Unexpected signing certificate for $($file.FullName)"
        }
    }
} finally {
    if (Test-Path $env:XDG_RUNTIME_DIR) { Remove-Item -Recurse -Force $env:XDG_RUNTIME_DIR }
}
