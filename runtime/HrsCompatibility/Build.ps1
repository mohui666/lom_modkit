param(
    [Parameter(Mandatory)][string]$GameRoot,
    [Parameter(Mandatory)][string]$SourceRoot
)
$ErrorActionPreference = 'Stop'
$game = (Resolve-Path -LiteralPath $GameRoot).Path
$source = (Resolve-Path -LiteralPath $SourceRoot).Path
$commit = git -C $source rev-parse HEAD
if ($LASTEXITCODE -ne 0 -or $commit -ne '075e72253edb83212c132ef551b47e33d25009c6') {
    throw 'Expected Binarizer/Plugin-DD2 Mortal commit 075e72253edb83212c132ef551b47e33d25009c6'
}
$dirty = git -C $source status --porcelain --untracked-files=all -- ModSupport LICENSE
if ($LASTEXITCODE -ne 0 -or $dirty) { throw 'Expected a clean ModSupport checkout' }
foreach ($file in @('Mortal_Data/Managed/Mortal.Story.dll','BepInEx/core/Unity.Addressables.dll',
    'BepInEx/plugins/NAudio.dll','BepInEx/plugins/LOMAssistant/Newtonsoft.Json.dll')) {
    if (!(Test-Path -LiteralPath (Join-Path $game $file) -PathType Leaf)) { throw "Missing $file" }
}
dotnet build "$PSScriptRoot/HrsCompatibility.csproj" -c Release "-p:GameRoot=$game" "-p:SupportRoot=$source/ModSupport"
if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
$folder = "$PSScriptRoot/bin/Release/net48"
Copy-Item -LiteralPath "$source/LICENSE" -Destination "$folder/Binarizer-MIT.txt"
Copy-Item -LiteralPath "$PSScriptRoot/README.md" -Destination "$folder/README.md"
