param([Parameter(Mandatory)][string]$GameRoot, [switch]$RequireCoffeeCoordination,
    [string]$ExpectedConflictOwner, [switch]$RequireThreePackages)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath $GameRoot).Path
$plugins = Join-Path $root 'BepInEx/plugins'
if (Get-ChildItem -LiteralPath $plugins -File -Recurse -Filter 'FunctionalPlugin_Binarizer.dll') {
    throw 'Old loader still present'
}
$log = Get-Content -LiteralPath "$root/BepInEx/LogOutput.log" -Encoding UTF8
$errorsFound = @($log | Where-Object { $_ -match '^\[Error|Exception|Could not load|\[Warning:\s*HRS|Loading \[plugin by Binarizer' })
if ($errorsFound.Count) { throw ($errorsFound -join [Environment]::NewLine) }
$checks = @('HRS compatibility ready: 223 scripts','story patches: 145, position patches: 13',
    'Wuling combat hooks enabled','Vanilla sprite fallback registered','Chainloader startup complete',
    'Loading \[咖啡伴侣 ', 'Loading \[MortalModHost ', '进入场景：Title')
foreach ($pattern in $checks) {
    if (!($log -match $pattern)) { throw "Missing log marker $pattern" }
}
if ($RequireThreePackages) {
    foreach ($pattern in @('4.17 与 HRS 已合并剧情补丁 47 章', 'mod 扫描完成：成功 3 个，注册脚本 968 个',
        '回歸雲裳傳', '夏侯崆峒神威')) {
        if (!($log -match [regex]::Escape($pattern))) { throw "Missing three-package marker $pattern" }
    }
}
if ($RequireCoffeeCoordination -or $RequireThreePackages) {
    $markers = @('CombatActionController.ModifyHealth', 'CombatManager.DisplayHealth',
        'BallWeapon.OnAttack', 'TitleManager.DisplayPartner', 'SaveSystem.AutoSaveBattleData',
        'LuaManager.ChangeScene')
    foreach ($name in $markers) {
        $pattern = 'MortalModHost\] HRS 和咖啡伴侣已协调：' + [regex]::Escape($name) + '$'
        if (@($log -match $pattern).Count -ne 1) { throw "Expected one coordination marker for $name" }
    }
    if ($log -match '检测到冲突的 Mod.*[（(]hrs\.') { throw 'HRS conflict warning still present' }
}
if ($ExpectedConflictOwner) {
    $pattern = '检测到冲突的 Mod.*[（(]' + [regex]::Escape($ExpectedConflictOwner) + '[）)]'
    if (!($log -match $pattern)) { throw "Missing conflict warning for $ExpectedConflictOwner" }
}
$modules = @('My Definition', 'Group Battle (Test)', 'July Support Animation', 'Line Mark',
    'Martial Skills', 'Mod Locale', 'Story Patch', 'Title Partner', 'Vanilla Sprite',
    'Wuling Combat', 'Wuling Item Skills')
foreach ($name in $modules) {
    $pattern = 'Loading \[HRS ' + [regex]::Escape($name) + ' \d'
    if (@($log -match $pattern).Count -ne 1) { throw "Expected one HRS module $name" }
}
$stories = Get-ChildItem -LiteralPath "$root/Mods/HaRyeongSeoEnhanced/story" -Recurse -File -Filter '*.lua'
if ($stories.Count -ne 223 -or ($stories.BaseName -match '^MOD_') -or
    ($stories.BaseName | Sort-Object -Unique).Count -ne 223) { throw 'Unexpected HRS story keys' }
Write-Output 'HRS 1.3.2 startup checks passed. Gameplay not tested.'
$log -match '检测到冲突的 Mod'
