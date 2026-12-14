# Run only on a disposable Actions worker. The receiving control owns no window focus.
if ($env:GITHUB_ACTIONS -ne "true" -or $env:RUNNER_ENVIRONMENT -ne "github-hosted") {
    throw "Requires a disposable GitHub runner"
}
Add-Type -AssemblyName System.Windows.Forms
$target = [System.Windows.Forms.TextBox]::new()
$target.Multiline = $true
[Console]::InputEncoding = [System.Text.UTF8Encoding]::new($false)
try {
    while ($null -ne ($line = [Console]::ReadLine())) {
        $text = ConvertFrom-Json -InputObject $line
        $target.Clear()
        [System.Windows.Forms.Clipboard]::SetText($text)
        $target.Paste()
        if ($target.Text -cne $text) { throw "Paste failed" }
        [Console]::WriteLine("ok")
    }
} finally {
    $target.Dispose()
}
