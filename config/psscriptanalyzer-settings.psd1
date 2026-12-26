@{
    # Rules intentionally excluded (documented, not blanket suppression):
    # - PSAvoidUsingWriteHost: repo PowerShell scripts use Write-Host for operator console output.
    # - PSAvoidUsingPositionalParameters: native-command and cmdlet positional args are established style.
    Severity = @('Error', 'Warning', 'Information')
    ExcludeRules = @(
        'PSAvoidUsingWriteHost'
        'PSAvoidUsingPositionalParameters'
    )
}
