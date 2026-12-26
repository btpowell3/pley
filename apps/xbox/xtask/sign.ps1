# Signs the app's package, bundles it and signs the bundle, for `cargo xtask package`: a console in
# Developer Mode installs only what is signed, by whoever the manifest names.
#
# signtool leaves the key of a .pfx file it is handed in the user's key folder, so the certificate
# goes into the user's store for as long as this runs, and out of it with its key.
param(
    [Parameter(Mandatory)] [string] $SignTool,
    [Parameter(Mandatory)] [string] $MakeAppx,
    # The folder with the package in it, and the bundle to make of it.
    [Parameter(Mandatory)] [string] $Packages,
    [Parameter(Mandatory)] [string] $Bundle,
    [Parameter(Mandatory)] [string] $Version,
    # Whom the manifest names.
    [Parameter(Mandatory)] [string] $Publisher,
    # A .pfx file, its password in XBOX_CERTIFICATE_PASSWORD; without one, a certificate is made.
    [string] $Certificate
)
$ErrorActionPreference = "Stop"
$namespace = "Security.Cryptography.X509Certificates"

if ($Certificate) {
    $bytes = [IO.File]::ReadAllBytes($Certificate)
    $password = "$env:XBOX_CERTIFICATE_PASSWORD"
} else {
    # It outlives its key, which goes when this ends: a package installs while its certificate is valid.
    $key = [Security.Cryptography.RSACng]::new(2048)
    $request = New-Object "$namespace.CertificateRequest" $Publisher, $key, "SHA256", ([Security.Cryptography.RSASignaturePadding]::Pkcs1)
    $uses = [Security.Cryptography.OidCollection]::new()
    # Signing programs.
    [void] $uses.Add([Security.Cryptography.Oid]::new("1.3.6.1.5.5.7.3.3"))
    $request.CertificateExtensions.Add((New-Object "$namespace.X509EnhancedKeyUsageExtension" $uses, $false))
    $request.CertificateExtensions.Add((New-Object "$namespace.X509BasicConstraintsExtension" $false, $false, 0, $false))
    $now = [DateTimeOffset]::UtcNow
    $password = [Guid]::NewGuid().ToString()
    $bytes = $request.CreateSelfSigned($now.AddDays(-1), $now.AddYears(10)).Export("Pfx", $password)
}

function Invoke-Tool([string] $Tool, [string[]] $Arguments) {
    $said = & $Tool @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$(Split-Path -Leaf $Tool) failed ($LASTEXITCODE):`n$($said -join "`n")" }
}

$signer = New-Object "$namespace.X509Certificate2" $bytes, $password, "UserKeySet, PersistKeySet"
$store = New-Object "$namespace.X509Store" "My", "CurrentUser"
$store.Open("ReadWrite")
try {
    $store.Add($signer)
    $sign = "sign", "/fd", "SHA256", "/s", "My", "/sha1", $signer.Thumbprint
    # The package first: the bundle's signature covers the package as it goes in.
    Get-ChildItem $Packages | ForEach-Object { Invoke-Tool $SignTool ($sign + $_.FullName) }
    Invoke-Tool $MakeAppx "bundle", "/o", "/bv", $Version, "/d", $Packages, "/p", $Bundle
    Invoke-Tool $SignTool ($sign + $Bundle)
} finally {
    $store.Remove($signer)
    $store.Close()
    $stored = [Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPrivateKey($signer)
    if ($stored -is [Security.Cryptography.RSACng]) {
        $stored.Key.Delete()
    } else {
        # A key of Windows' older kind goes with the object.
        $stored.PersistKeyInCsp = $false
        $stored.Clear()
    }
}
