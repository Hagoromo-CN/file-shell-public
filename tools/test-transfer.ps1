# test-transfer.ps1 -- Automated file transfer test (simulates server + receiver)
# Usage: powershell -ExecutionPolicy Bypass -File tools/test-transfer.ps1

$ErrorActionPreference = 'Stop'
$exe = 'H:\File_Shell\server\target\release\file-shell.exe'
$testFile = 'H:\File_Shell\selftest-test.bin'
$testContent = [Text.Encoding]::UTF8.GetBytes("File Shell selftest $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')")
[IO.File]::WriteAllBytes($testFile, $testContent)
$sha256 = (Get-FileHash $testFile -Algorithm SHA256).Hash.ToLower()

Write-Output '=== File Shell Automated Transfer Test ==='
Write-Output "Test file: $testFile ($($testContent.Length) bytes)"
Write-Output "SHA-256: $sha256"
Write-Output ''

# Start server
$p = Start-Process -FilePath $exe -PassThru -WindowStyle Hidden -RedirectStandardOutput 'H:\File_Shell\.test-srv-out.log' -RedirectStandardError 'H:\File_Shell\.test-srv-err.log'
Start-Sleep -Seconds 2
$port = (Get-NetTCPConnection -OwningProcess $p.Id -State Listen -ErrorAction SilentlyContinue | Where-Object { $_.LocalAddress -eq '127.0.0.1' } | Select-Object -First 1).LocalPort
if (-not $port) { Write-Output 'FAIL: server not started'; Stop-Process -Id $p.Id -Force; exit 1 }
Write-Output "OK: server started (HTTP port $port)"
$base = "http://127.0.0.1:$port"

# Get actual PIN from server
$pin = (Invoke-RestMethod -Uri "$base/api/pin" -TimeoutSec 5).pin
Write-Output "Server PIN: $pin"
$headers = @{ 'x-pin' = $pin }

$script:pass = 0; $script:fail = 0
function Check($name, $cond, $detail='') {
    if ($cond) { Write-Output "  PASS: $name"; $script:pass++ }
    else { Write-Output "  FAIL: $name $detail"; $script:fail++ }
}

try {
    # 1. Server init
    Write-Output ''; Write-Output '--- 1. Server init ---'
    Check 'Server running' ($port -gt 0)

    # 2. Receiver connects
    Write-Output ''; Write-Output '--- 2. Receiver connects ---'
    $filesResp = Invoke-RestMethod -Uri "$base/api/files" -Headers $headers -TimeoutSec 5
    Check 'PIN auth /api/files' ($filesResp.count -ge 0)

    # 3. Sender registers file
    Write-Output ''; Write-Output '--- 3. Sender registers file ---'
    $manifest = @{ files = @(@{ name = 'selftest-test.bin'; size = $testContent.Length; sha256 = $sha256 }) } | ConvertTo-Json -Compress
    $reqResp = Invoke-RestMethod -Uri "$base/api/upload/request" -Method POST -Headers $headers -Body $manifest -ContentType 'application/json' -TimeoutSec 5
    $requestId = $reqResp.request_id
    Check 'Register file' ($requestId -ne $null -and $requestId -ne '') "request_id=$requestId"

    # 4. Sender uploads to staging (use curl.exe for multipart)
    Write-Output ''; Write-Output '--- 4. Sender uploads file ---'
    $uploadResult = & curl.exe -s -S -X POST "$base/api/upload" -H "x-pin: $pin" -F "request=$requestId" -F "files=@$testFile" 2>&1
    Write-Output "  Upload response: $uploadResult"
    $uploadResp = $uploadResult | ConvertFrom-Json
    Check 'Upload to staging' ($uploadResp.ok -eq $true) "staged=$($uploadResp.staged)"

    # 5. Receiver sees pending request
    Write-Output ''; Write-Output '--- 5. Receiver sees pending ---'
    $pendingResp = Invoke-RestMethod -Uri "$base/api/upload/requests" -Headers $headers -TimeoutSec 5
    $pending = $pendingResp.requests | Where-Object { $_.id -eq $requestId }
    Check 'Pending request visible' ($pending -ne $null) "count=$($pendingResp.requests.Count)"
    if ($pending) {
        Check 'Filename correct' ($pending.files[0].name -eq 'selftest-test.bin')
        Check 'File size correct' ($pending.files[0].size -eq $testContent.Length)
        Check 'SHA-256 correct' ($pending.files[0].sha256 -eq $sha256)
    }

    # Check staging directory
    Write-Output ''; Write-Output '--- 5b. Check staging dir ---'
    $rtDir = 'H:\File_Shell'
    $stagingDir = Get-ChildItem "$rtDir\.uploads\_pending" -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -eq $requestId }
    if ($stagingDir) {
        Write-Output "  Staging dir: $($stagingDir.FullName)"
        Get-ChildItem $stagingDir.FullName -ErrorAction SilentlyContinue | ForEach-Object { Write-Output "    $($_.Name) ($($_.Length) bytes)" }
    } else {
        Write-Output "  Staging dir not found for request $requestId"
        Get-ChildItem "$rtDir\.uploads\_pending" -ErrorAction SilentlyContinue | ForEach-Object { Write-Output "    dir: $($_.Name)" }
    }

    # 6. Receiver confirms accept
    Write-Output ''; Write-Output '--- 6. Receiver confirms ---'
    $confirmBody = @{ request_id = $requestId; accept = $true } | ConvertTo-Json -Compress
    $confirmResp = Invoke-RestMethod -Uri "$base/api/upload/confirm" -Method POST -Headers $headers -Body $confirmBody -ContentType 'application/json' -TimeoutSec 5
    Write-Output "  Confirm response: $($confirmResp | ConvertTo-Json -Compress)"
    Check 'Confirm accept' ($confirmResp.ok -eq $true) "landed=$($confirmResp.landed -join ',')"
    $landedName = $confirmResp.landed | Select-Object -First 1

    # 7. Verify file landed
    Write-Output ''; Write-Output '--- 7. Verify file landed ---'
    $dlDir = (Invoke-RestMethod -Uri "$base/api/info" -TimeoutSec 5).download_dir
    Write-Output "  Download dir: $dlDir"
    $landedFile = if ($landedName) { Join-Path $dlDir $landedName } else { Join-Path $dlDir 'selftest-test.bin' }
    Write-Output "  Checking: $landedFile"
    Check 'File landed' (Test-Path $landedFile)
    if (Test-Path $landedFile) {
        $landedHash = (Get-FileHash $landedFile -Algorithm SHA256).Hash.ToLower()
        Check 'SHA-256 match' ($landedHash -eq $sha256) "got=$landedHash"
        Check 'Size match' ((Get-Item $landedFile).Length -eq $testContent.Length)
    } else {
        # Check what's in download dir
        Write-Output "  Files in download dir:"
        Get-ChildItem $dlDir -ErrorAction SilentlyContinue | ForEach-Object { Write-Output "    $($_.Name) ($($_.Length) bytes)" }
    }

    # 8. Cleanup
    Write-Output ''; Write-Output '--- 8. Cleanup ---'
    Remove-Item $landedFile -Force -ErrorAction SilentlyContinue
    Remove-Item $testFile -Force -ErrorAction SilentlyContinue
    Write-Output '  PASS: test files cleaned'

} catch {
    Write-Output "FAIL: test exception: $_"
    $script:fail++
} finally {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
}

Write-Output ''
Write-Output '=== Test Result ==='
Write-Output "PASS: $script:pass  FAIL: $script:fail"
if ($script:fail -eq 0) { Write-Output 'ALL PASS! File transfer works!' }
else { Write-Output 'SOME FAILED, please check' }
