<#
.SYNOPSIS
GTAKaliw pre-launch configurator and runtime manager (Midnight Blue UI).
Works both from the repository root and when staged beside GTA6.exe.
#>
[CmdletBinding()]
param(
    [string]$TargetDir,
    [string]$SettingsPath
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
[System.Windows.Forms.Application]::EnableVisualStyles()

# --- Resolve directories ---
$scriptDir = Split-Path -Parent $PSCommandPath
$parentDir = Split-Path -Parent $scriptDir
if (-not $TargetDir) {
    if (Test-Path -LiteralPath (Join-Path $parentDir 'GTA6.exe')) {
        $TargetDir = $parentDir
    } elseif (Test-Path -LiteralPath (Join-Path $parentDir 'target\release\GTA6.exe')) {
        $TargetDir = Join-Path $parentDir 'target\release'
    } else {
        $TargetDir = $parentDir
    }
}
$getRuntimesScript = Join-Path $scriptDir 'get-runtimes.ps1'
if (-not (Test-Path -LiteralPath $getRuntimesScript)) {
    $alt = Join-Path $parentDir 'scripts\get-runtimes.ps1'
    if (Test-Path -LiteralPath $alt) { $getRuntimesScript = $alt }
}
if (-not $SettingsPath) {
    $SettingsPath = Join-Path $env:LOCALAPPDATA 'gta6\data\7952987A\settings.ini'
    # (Before the first start of a version with one place for everything.)
    $before = Join-Path $env:LOCALAPPDATA 'larp\data\7952987A\settings.ini'
    if (-not (Test-Path -LiteralPath $SettingsPath) -and (Test-Path -LiteralPath $before)) { $SettingsPath = $before }
}

# --- Midnight Blue Palette ---
$cBg       = [System.Drawing.Color]::FromArgb(7, 11, 22)     # #070b16
$cPanel    = [System.Drawing.Color]::FromArgb(12, 18, 34)    # #0c1222
$cSurface  = [System.Drawing.Color]::FromArgb(19, 28, 51)    # #131c33
$cHover    = [System.Drawing.Color]::FromArgb(27, 39, 71)    # #1b2747
$cAccent   = [System.Drawing.Color]::FromArgb(29, 78, 216)   # #1d4ed8
$cText     = [System.Drawing.Color]::FromArgb(234, 240, 255)
$cMuted    = [System.Drawing.Color]::FromArgb(148, 163, 194)
$cOk       = [System.Drawing.Color]::FromArgb(52, 211, 153)
$cWarn     = [System.Drawing.Color]::FromArgb(251, 191, 36)
$cBorder   = [System.Drawing.Color]::FromArgb(38, 54, 92)

$fontTitle = New-Object System.Drawing.Font('Segoe UI', 14, [System.Drawing.FontStyle]::Bold)
$fontSub   = New-Object System.Drawing.Font('Segoe UI', 9, [System.Drawing.FontStyle]::Regular)
$fontHead  = New-Object System.Drawing.Font('Segoe UI', 10, [System.Drawing.FontStyle]::Bold)
$fontUi    = New-Object System.Drawing.Font('Segoe UI', 9.25, [System.Drawing.FontStyle]::Regular)
$fontMono  = New-Object System.Drawing.Font('Consolas', 8.5, [System.Drawing.FontStyle]::Regular)

# --- Settings INI helpers ---
function Read-IniMap {
    param([string]$Path)
    $map = @{}
    if (-not (Test-Path -LiteralPath $Path)) { return $map }
    foreach ($line in (Get-Content -LiteralPath $Path -Encoding UTF8)) {
        $t = $line.Trim()
        if (-not $t -or $t.StartsWith(';') -or $t.StartsWith('#') -or $t.StartsWith('[')) { continue }
        $idx = $t.IndexOf('=')
        if ($idx -le 0) { continue }
        $k = $t.Substring(0, $idx).Trim()
        $v = $t.Substring($idx + 1).Split(';')[0].Split('#')[0].Trim()
        $map[$k] = $v
    }
    return $map
}

function Write-IniValues {
    param([string]$Path, [hashtable]$Values)
    $dir = Split-Path -Parent $Path
    if (-not (Test-Path -LiteralPath $dir)) {
        New-Item -ItemType Directory -Path $dir -Force | Out-Null
    }
    $lines = New-Object System.Collections.Generic.List[string]
    $seen = @{}
    if (Test-Path -LiteralPath $Path) {
        foreach ($line in (Get-Content -LiteralPath $Path -Encoding UTF8)) {
            $t = $line.Trim()
            if ($t -and -not $t.StartsWith(';') -and -not $t.StartsWith('#') -and -not $t.StartsWith('[')) {
                $idx = $t.IndexOf('=')
                if ($idx -gt 0) {
                    $k = $t.Substring(0, $idx).Trim()
                    if ($Values.ContainsKey($k)) {
                        $lines.Add("$k = $($Values[$k])")
                        $seen[$k] = $true
                        continue
                    }
                }
            }
            $lines.Add($line)
        }
    } else {
        $lines.Add('; GTAKaliw settings.ini')
        $lines.Add('[picture]')
    }
    $missing = @($Values.Keys | Where-Object { -not $seen.ContainsKey($_) })
    if ($missing.Count -gt 0) {
        $picIdx = -1
        for ($i = 0; $i -lt $lines.Count; $i++) {
            if ($lines[$i].Trim() -eq '[picture]') { $picIdx = $i; break }
        }
        if ($picIdx -lt 0) {
            if ($lines.Count -gt 0) { $lines.Add('') }
            $lines.Add('[picture]')
            $picIdx = $lines.Count - 1
        }
        $insertAt = $picIdx + 1
        foreach ($k in $missing) {
            $lines.Insert($insertAt, "$k = $($Values[$k])")
            $insertAt++
        }
    }
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllLines($Path, $lines, $utf8NoBom)
}

# --- Runtime definitions ---
$runtimeItems = @(
    @{ Id = 'D3D12';        Name = 'Direct3D 12 Agility SDK (1.620.2)'; Files = @('D3D12\D3D12Core.dll') },
    @{ Id = 'SDL3';         Name = 'SDL3 (Gamepads)';                   Files = @('SDL3.dll') },
    @{ Id = 'DLSS';         Name = 'NVIDIA DLSS (Super Resolution)';    Files = @('dlss\nvngx_dlss.dll') },
    @{ Id = 'DLSSRR';       Name = 'NVIDIA DLSS Ray Reconstruction';    Files = @('dlss\nvngx_dlssd.dll') },
    @{ Id = 'DLSSLATEWARP'; Name = 'NVIDIA Reflex 2 Latewarp';          Files = @('dlss\nvngx_latewarp.dll') },
    @{ Id = 'Streamline';   Name = 'NVIDIA Streamline (DLSS FG)';       Files = @('streamline\sl.interposer.dll','streamline\sl.common.dll','streamline\sl.dlss_g.dll','streamline\sl.reflex.dll','streamline\sl.pcl.dll','streamline\nvngx_dlssg.dll') },
    @{ Id = 'MFG';          Name = 'Universal MFG-Unlocker (3x/4x)';    Files = @('mfg\MFGUnlocker.dll') },
    @{ Id = 'FSR';          Name = 'AMD FidelityFX SDK (FSR)';          Files = @('fsr\amd_fidelityfx_loader_dx12.dll','fsr\amd_fidelityfx_upscaler_dx12.dll','fsr\amd_fidelityfx_framegeneration_dx12.dll') },
    @{ Id = 'XeSS';         Name = 'Intel XeSS SDK';                    Files = @('xess\libxess.dll') }
)

function Get-RuntimeCounts {
    param([hashtable]$Item)
    $have = 0
    foreach ($rel in $Item.Files) {
        if (Test-Path -LiteralPath (Join-Path $TargetDir $rel)) { $have++ }
    }
    return @{ Have = $have; Total = $Item.Files.Count }
}

function Invoke-RuntimeInstall {
    param([string[]]$Components, [System.Windows.Forms.TextBox]$LogBox)
    if (-not (Test-Path -LiteralPath $getRuntimesScript)) {
        $LogBox.AppendText("ERRO: get-runtimes.ps1 nao encontrado em $scriptDir`r`n")
        return
    }
    $compArg = ($Components -join ',')
    $LogBox.AppendText("> Instalando [$compArg] em $TargetDir ...`r`n")
    $form.Cursor = [System.Windows.Forms.Cursors]::WaitCursor
    $form.Refresh()
    try {
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = 'powershell.exe'
        $psi.Arguments = "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File `"$getRuntimesScript`" -Destination `"$TargetDir`" -Components $compArg"
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        $psi.UseShellExecute = $false
        $psi.CreateNoWindow = $true
        $proc = [System.Diagnostics.Process]::Start($psi)
        $stdout = $proc.StandardOutput.ReadToEnd()
        $stderr = $proc.StandardError.ReadToEnd()
        $proc.WaitForExit()
        if ($stdout.Trim()) { $LogBox.AppendText("$($stdout.Trim())`r`n") }
        if ($stderr.Trim()) { $LogBox.AppendText("STDERR: $($stderr.Trim())`r`n") }
        if ($proc.ExitCode -eq 0) {
            $LogBox.AppendText("[OK] Concluido com sucesso.`r`n")
        } else {
            $LogBox.AppendText("[AVISO] Saiu com codigo $($proc.ExitCode).`r`n")
        }
    } catch {
        $LogBox.AppendText("ERRO: $_`r`n")
    } finally {
        $form.Cursor = [System.Windows.Forms.Cursors]::Default
        Update-RuntimeStatuses
    }
}

# --- Main Form ---
$form = New-Object System.Windows.Forms.Form
$form.Text = 'GTAKaliw - Configurador e Runtimes'
$form.Size = New-Object System.Drawing.Size(880, 650)
$form.MinimumSize = New-Object System.Drawing.Size(880, 650)
$form.StartPosition = [System.Windows.Forms.FormStartPosition]::CenterScreen
$form.BackColor = $cBg
$form.ForeColor = $cText
$form.Font = $fontUi

$icoCandidate = Join-Path $parentDir 'assets\gtakaliw.ico'
if (Test-Path -LiteralPath $icoCandidate) {
    try { $form.Icon = New-Object System.Drawing.Icon($icoCandidate) } catch {}
} elseif (Test-Path -LiteralPath (Join-Path $TargetDir 'GTA6.exe')) {
    try { $form.Icon = [System.Drawing.Icon]::ExtractAssociatedIcon((Join-Path $TargetDir 'GTA6.exe')) } catch {}
}

# Header
$header = New-Object System.Windows.Forms.Panel
$header.Location = New-Object System.Drawing.Point(0, 0)
$header.Size = New-Object System.Drawing.Size(880, 68)
$header.BackColor = $cPanel
$header.Anchor = 'Top,Left,Right'
$form.Controls.Add($header)

$lblTitle = New-Object System.Windows.Forms.Label
$lblTitle.Text = 'GTAKaliw'
$lblTitle.Font = $fontTitle
$lblTitle.ForeColor = $cText
$lblTitle.Location = New-Object System.Drawing.Point(20, 12)
$lblTitle.AutoSize = $true
$header.Controls.Add($lblTitle)

$lblSub = New-Object System.Windows.Forms.Label
$lblSub.Text = "Configuracao pre-jogo e gerenciamento de runtimes   |   Pasta: $TargetDir"
$lblSub.Font = $fontSub
$lblSub.ForeColor = $cMuted
$lblSub.Location = New-Object System.Drawing.Point(22, 40)
$lblSub.AutoSize = $true
$header.Controls.Add($lblSub)

# Left Panel: Pre-launch settings
$leftPanel = New-Object System.Windows.Forms.Panel
$leftPanel.Location = New-Object System.Drawing.Point(18, 84)
$leftPanel.Size = New-Object System.Drawing.Size(340, 412)
$leftPanel.BackColor = $cPanel
$leftPanel.BorderStyle = [System.Windows.Forms.BorderStyle]::FixedSingle
$form.Controls.Add($leftPanel)

$lblSettingsHead = New-Object System.Windows.Forms.Label
$lblSettingsHead.Text = 'Configuracoes antes de iniciar'
$lblSettingsHead.Font = $fontHead
$lblSettingsHead.ForeColor = $cText
$lblSettingsHead.Location = New-Object System.Drawing.Point(14, 12)
$lblSettingsHead.AutoSize = $true
$leftPanel.Controls.Add($lblSettingsHead)

function New-RowCombo {
    param([int]$Y, [string]$LabelText, [string[]]$Choices, [string]$Selected)
    $lbl = New-Object System.Windows.Forms.Label
    $lbl.Text = $LabelText
    $lbl.ForeColor = $cMuted
    $lbl.Location = New-Object System.Drawing.Point(14, ($Y + 4))
    $lbl.Size = New-Object System.Drawing.Size(130, 22)
    $leftPanel.Controls.Add($lbl)

    $cb = New-Object System.Windows.Forms.ComboBox
    $cb.Location = New-Object System.Drawing.Point(150, $Y)
    $cb.Size = New-Object System.Drawing.Size(172, 26)
    $cb.DropDownStyle = [System.Windows.Forms.ComboBoxStyle]::DropDownList
    $cb.BackColor = $cSurface
    $cb.ForeColor = $cText
    $cb.FlatStyle = [System.Windows.Forms.FlatStyle]::Flat
    foreach ($ch in $Choices) { [void]$cb.Items.Add($ch) }
    $idx = $cb.FindStringExact($Selected)
    if ($idx -lt 0) { $idx = 0 }
    $cb.SelectedIndex = $idx
    $leftPanel.Controls.Add($cb)
    return $cb
}

$cur = Read-IniMap -Path $SettingsPath
function Get-IniOr { param([string]$Key, [string]$Fallback) if ($cur.ContainsKey($Key) -and $cur[$Key] -ne '') { return $cur[$Key] } else { return $Fallback } }

$cbRes = New-RowCombo 48  'Resolucao' @(
    '1920x1080', '1280x720', '1280x800', '1664x936', '1680x1050',
    '1920x1200', '2560x1440', '2560x1600', '3440x1440', '3840x2160', '3840x2400'
) (Get-IniOr 'resolution' '1920x1080')

$cbDisplay = New-RowCombo 86  'Modo de tela'   @('borderless', 'windowed') (Get-IniOr 'display_mode' 'borderless')
$cbUpscale = New-RowCombo 124 'Upscaler'       @('default', 'dlss', 'fsr', 'xess', 'off') (Get-IniOr 'upscaler' 'default')
$cbUpMode  = New-RowCombo 162 'Modo upscaler'  @('default', 'ultra quality', 'quality', 'balanced', 'performance', 'ultra performance') (Get-IniOr 'upscaler_mode' 'default')
$cbFg      = New-RowCombo 200 'Frame Gen'      @('off', '2x', '3x', '4x') (Get-IniOr 'frame_generation' 'off')
$cbFgType  = New-RowCombo 238 'Tipo Frame Gen' @('default', 'dlss', 'fsr', 'xess') (Get-IniOr 'frame_generator' 'default')
$cbReflex  = New-RowCombo 276 'NVIDIA Reflex'  @('on', 'boost', 'off') $( $r = Get-IniOr 'reflex' 'on'; if ($r -eq 'default') { 'on' } else { $r } )
$cbFps     = New-RowCombo 314 'Limite de FPS'  @('60', '30', '40', '45', '90', '120', '0') $( $f = Get-IniOr 'frame_rate' '60'; if ($f -eq 'default') { '60' } else { $f } )

$btnSave = New-Object System.Windows.Forms.Button
$btnSave.Text = 'Salvar configuracoes'
$btnSave.Location = New-Object System.Drawing.Point(14, 356)
$btnSave.Size = New-Object System.Drawing.Size(150, 38)
$btnSave.BackColor = $cAccent
$btnSave.ForeColor = [System.Drawing.Color]::White
$btnSave.FlatStyle = [System.Windows.Forms.FlatStyle]::Flat
$btnSave.FlatAppearance.BorderSize = 0
$btnSave.Cursor = [System.Windows.Forms.Cursors]::Hand
$leftPanel.Controls.Add($btnSave)

$btnLowMem = New-Object System.Windows.Forms.Button
$btnLowMem.Text = 'Preset Ultra PC (6GB VRAM)'
$btnLowMem.Location = New-Object System.Drawing.Point(172, 356)
$btnLowMem.Size = New-Object System.Drawing.Size(150, 38)
$btnLowMem.BackColor = $cSurface
$btnLowMem.ForeColor = $cOk
$btnLowMem.FlatStyle = [System.Windows.Forms.FlatStyle]::Flat
$btnLowMem.FlatAppearance.BorderColor = $cBorder
$btnLowMem.Cursor = [System.Windows.Forms.Cursors]::Hand
$leftPanel.Controls.Add($btnLowMem)

# Right Panel: Runtimes
$rightPanel = New-Object System.Windows.Forms.Panel
$rightPanel.Location = New-Object System.Drawing.Point(374, 84)
$rightPanel.Size = New-Object System.Drawing.Size(472, 412)
$rightPanel.BackColor = $cPanel
$rightPanel.BorderStyle = [System.Windows.Forms.BorderStyle]::FixedSingle
$form.Controls.Add($rightPanel)

$lblRtHead = New-Object System.Windows.Forms.Label
$lblRtHead.Text = 'Runtimes (DLSS / Streamline / FSR / XeSS / D3D12)'
$lblRtHead.Font = $fontHead
$lblRtHead.ForeColor = $cText
$lblRtHead.Location = New-Object System.Drawing.Point(14, 12)
$lblRtHead.AutoSize = $true
$rightPanel.Controls.Add($lblRtHead)

$statusLabels = @{}
$y = 42
foreach ($item in $runtimeItems) {
    $lblName = New-Object System.Windows.Forms.Label
    $lblName.Text = $item.Name
    $lblName.ForeColor = $cText
    $lblName.Location = New-Object System.Drawing.Point(14, ($y + 4))
    $lblName.Size = New-Object System.Drawing.Size(268, 22)
    $rightPanel.Controls.Add($lblName)

    $lblSt = New-Object System.Windows.Forms.Label
    $lblSt.Text = '...'
    $lblSt.Location = New-Object System.Drawing.Point(286, ($y + 4))
    $lblSt.Size = New-Object System.Drawing.Size(76, 22)
    $lblSt.TextAlign = [System.Drawing.ContentAlignment]::MiddleRight
    $rightPanel.Controls.Add($lblSt)
    $statusLabels[$item.Id] = $lblSt

    $btnOne = New-Object System.Windows.Forms.Button
    $btnOne.Text = 'Instalar'
    $btnOne.Tag = $item.Id
    $btnOne.Location = New-Object System.Drawing.Point(370, $y)
    $btnOne.Size = New-Object System.Drawing.Size(86, 26)
    $btnOne.BackColor = $cSurface
    $btnOne.ForeColor = $cText
    $btnOne.FlatStyle = [System.Windows.Forms.FlatStyle]::Flat
    $btnOne.FlatAppearance.BorderColor = $cBorder
    $btnOne.Cursor = [System.Windows.Forms.Cursors]::Hand
    $btnOne.Add_Click({
        param($sender, $e)
        Invoke-RuntimeInstall -Components @([string]$sender.Tag) -LogBox $txtLog
    })
    $rightPanel.Controls.Add($btnOne)
    $y += 32
}

$btnAll = New-Object System.Windows.Forms.Button
$btnAll.Text = 'Baixar todos'
$btnAll.Location = New-Object System.Drawing.Point(14, 336)
$btnAll.Size = New-Object System.Drawing.Size(180, 32)
$btnAll.BackColor = $cAccent
$btnAll.ForeColor = [System.Drawing.Color]::White
$btnAll.FlatStyle = [System.Windows.Forms.FlatStyle]::Flat
$btnAll.FlatAppearance.BorderSize = 0
$btnAll.Cursor = [System.Windows.Forms.Cursors]::Hand
$rightPanel.Controls.Add($btnAll)

function Invoke-NvProfile {
    $exe = Join-Path $TargetDir 'GTA6.exe'
    if (-not (Test-Path -LiteralPath $exe)) {
        $txtLog.AppendText("AVISO: GTA6.exe nao encontrado em $TargetDir`r`n")
        return
    }
    $txtLog.AppendText("> Aplicando NV-Profile shader heap (0x001abc0f, pode pedir UAC)...`r`n")
    try {
        $proc = Start-Process -FilePath $exe -ArgumentList @('nvprofile') -Verb RunAs -Wait -PassThru
        switch ($proc.ExitCode) {
            0 { $txtLog.AppendText("[OK] NV-Profile ativado com sucesso para $exe.`r`n") }
            2 { $txtLog.AppendText("[AVISO] NV-Profile precisa de permissao de Administrador (codigo 2).`r`n") }
            3 { $txtLog.AppendText("[INFO] NV-Profile nao aplicavel nesta GPU/driver (codigo 3).`r`n") }
            default { $txtLog.AppendText("[AVISO] NV-Profile saiu com codigo $($proc.ExitCode).`r`n") }
        }
    } catch {
        $txtLog.AppendText("AVISO: NV-Profile cancelado ou falhou: $_`r`n")
    }
}

$btnNvActivate = New-Object System.Windows.Forms.Button
$btnNvActivate.Text = 'Ativar NV-Profile (Admin)'
$btnNvActivate.Location = New-Object System.Drawing.Point(210, 336)
$btnNvActivate.Size = New-Object System.Drawing.Size(246, 32)
$btnNvActivate.BackColor = $cSurface
$btnNvActivate.ForeColor = $cOk
$btnNvActivate.FlatStyle = [System.Windows.Forms.FlatStyle]::Flat
$btnNvActivate.FlatAppearance.BorderColor = $cBorder
$btnNvActivate.Cursor = [System.Windows.Forms.Cursors]::Hand
$btnNvActivate.Add_Click({ Invoke-NvProfile })
$rightPanel.Controls.Add($btnNvActivate)

$lblHint = New-Object System.Windows.Forms.Label
$lblHint.Text = 'No AmericasLauncher, o jogo usa settings.ini (ou LARP_RESOLUTION se definido).'
$lblHint.ForeColor = $cMuted
$lblHint.Font = $fontSub
$lblHint.Location = New-Object System.Drawing.Point(14, 378)
$lblHint.AutoSize = $true
$rightPanel.Controls.Add($lblHint)

# Log box
$txtLog = New-Object System.Windows.Forms.TextBox
$txtLog.Multiline = $true
$txtLog.ReadOnly = $true
$txtLog.ScrollBars = [System.Windows.Forms.ScrollBars]::Vertical
$txtLog.Location = New-Object System.Drawing.Point(18, 510)
$txtLog.Size = New-Object System.Drawing.Size(828, 86)
$txtLog.BackColor = $cPanel
$txtLog.ForeColor = $cText
$txtLog.Font = $fontMono
$txtLog.BorderStyle = [System.Windows.Forms.BorderStyle]::FixedSingle
$form.Controls.Add($txtLog)

function Update-RuntimeStatuses {
    foreach ($item in $runtimeItems) {
        $counts = Get-RuntimeCounts -Item $item
        $lbl = $statusLabels[$item.Id]
        $lbl.Text = "$($counts.Have)/$($counts.Total)"
        if ($counts.Have -eq $counts.Total) {
            $lbl.ForeColor = $cOk
        } else {
            $lbl.ForeColor = $cWarn
        }
    }
}

$btnSave.Add_Click({
    $vals = @{
        resolution       = [string]$cbRes.SelectedItem
        display_mode     = [string]$cbDisplay.SelectedItem
        upscaler         = [string]$cbUpscale.SelectedItem
        upscaler_mode    = [string]$cbUpMode.SelectedItem
        frame_generation = [string]$cbFg.SelectedItem
        frame_generator  = [string]$cbFgType.SelectedItem
        reflex           = [string]$cbReflex.SelectedItem
        frame_rate       = [string]$cbFps.SelectedItem
    }
    try {
        Write-IniValues -Path $SettingsPath -Values $vals
        $txtLog.AppendText("[OK] Configuracoes salvas em $SettingsPath (resolution=$($vals.resolution), fg=$($vals.frame_generation), reflex=$($vals.reflex)).`r`n")
    } catch {
        $txtLog.AppendText("ERRO ao salvar settings.ini: $_`r`n")
    }
})

$btnLowMem.Add_Click({
    $preset = @{
        resolution       = '1920x1080'
        display_mode     = 'borderless'
        upscaler         = 'default'
        upscaler_mode    = 'quality'
        texture_detail   = 'full'
        draw_scale       = '100%'
        crowd_density    = '100%'
        traffic_density  = '100%'
        frame_generation = 'off'
        frame_generator  = 'default'
        reflex           = 'on'
        frame_rate       = '60'
    }
    try {
        Write-IniValues -Path $SettingsPath -Values $preset
        foreach ($pair in @(
            @($cbRes, $preset.resolution),
            @($cbDisplay, $preset.display_mode),
            @($cbUpscale, $preset.upscaler),
            @($cbUpMode, $preset.upscaler_mode),
            @($cbFg, $preset.frame_generation),
            @($cbFgType, $preset.frame_generator),
            @($cbReflex, $preset.reflex),
            @($cbFps, $preset.frame_rate)
        )) {
            $i = $pair[0].FindStringExact($pair[1])
            if ($i -ge 0) { $pair[0].SelectedIndex = $i }
        }
        $txtLog.AppendText("[OK] Preset Ultra PC (6GB VRAM) aplicado em $SettingsPath (1080p, DLSS/FSR Quality, texture=full, draw/crowd/traffic=100%, Reflex=on, FG=off).`r`n")
    } catch {
        $txtLog.AppendText("ERRO ao aplicar preset Ultra PC: $_`r`n")
    }
})

$btnAll.Add_Click({
    $allIds = $runtimeItems | ForEach-Object { $_.Id }
    Invoke-RuntimeInstall -Components $allIds -LogBox $txtLog
})

$txtLog.AppendText("GTAKaliw pronto. Settings: $SettingsPath`r`n")
$nvExeCheck = Join-Path $TargetDir 'GTA6.exe'
if (Test-Path -LiteralPath $nvExeCheck) {
    try {
        $psiNv = New-Object System.Diagnostics.ProcessStartInfo
        $psiNv.FileName = $nvExeCheck
        $psiNv.Arguments = 'nvprofile'
        $psiNv.RedirectStandardOutput = $true
        $psiNv.RedirectStandardError = $true
        $psiNv.UseShellExecute = $false
        $psiNv.CreateNoWindow = $true
        $pNv = [System.Diagnostics.Process]::Start($psiNv)
        $outNv = $pNv.StandardOutput.ReadToEnd().Trim()
        $pNv.WaitForExit()
        if ($pNv.ExitCode -eq 0) {
            $txtLog.AppendText("[OK] $outNv`r`n")
        } elseif ($pNv.ExitCode -eq 2) {
            $txtLog.AppendText("[AVISO] NV-Profile ainda NAO esta ativo! Clique em 'Ativar NV-Profile (Admin)' acima para ganho enorme de FPS.`r`n")
        } elseif ($outNv) {
            $txtLog.AppendText("[INFO] $outNv`r`n")
        }
    } catch {}
}
Update-RuntimeStatuses
[void]$form.ShowDialog()
