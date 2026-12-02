# gpui-kit 官方文档共享目录 bootstrap 脚本
# 用途：在新机器/新环境一键重建 gpui-kit 共享文档（下载全文 + 自动生成行号索引与项目版本对照表）
# 用法示例：
#   powershell -ExecutionPolicy Bypass -File setup-gpui-kit-docs.ps1 -Projects "D:\work\my-app","E:\repo\another-gpui-project"
#   -Projects 传项目根目录列表（含 Cargo.lock 的 Rust 项目），自动提取各自的 gpui-kit 版本
#   -Projects 不传时仅重建索引（版本对照表为空）
param(
    [string[]]$Projects = @()
)

# -File 模式下命令行的 "a","b" 会被合并成单字符串 "a,b"，这里统一拆开兼容两种传法
$Projects = @($Projects | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })

$ErrorActionPreference = "Stop"
$docFile = Join-Path $PSScriptRoot "gpui-kit-llms-full.txt"
$idxFile = Join-Path $PSScriptRoot "GPUI-KIT-DOC-INDEX.md"
$url = "https://gpui-kit.com/llms-full.txt"

# 1. 下载文档全文（已存在则跳过，如需强制更新请先删除旧文件）
if (!(Test-Path $docFile)) {
    Write-Host "[1/3] downloading $url ..."
    Invoke-WebRequest -Uri $url -OutFile $docFile -TimeoutSec 300
} else {
    Write-Host "[1/3] doc already exists, skip download: $docFile"
}

# 2. 从各项目 Cargo.lock 提取 gpui-kit 锁定版本，生成版本对照表
Write-Host "[2/3] scanning projects for gpui-kit versions ..."
$verRows = ""
foreach ($p in $Projects) {
    $lock = Join-Path $p "Cargo.lock"
    if (!(Test-Path $lock)) { Write-Host "  skip (no Cargo.lock): $p"; continue }
    $hit = Select-String -Path $lock -Pattern 'name = "gpui-kit"' -Context 0,1
    if ($hit) {
        $ver = ($hit[0].Context.PostContext[0] -replace '.*version = "(.*)".*', '$1')
        $name = Split-Path $p -Leaf
        $verRows += "> | $name | $ver | ~/.cargo/registry/src/.../gpui-component-$ver/ |`n"
        Write-Host "  $name -> gpui-kit $ver"
    }
}

# 3. 生成章节行号索引（章节以 --- 分隔，标题位于 Source 行前 2 行）
Write-Host "[3/3] building chapter index ..."
$lines = [System.IO.File]::ReadAllLines($docFile)
$sb = New-Object System.Text.StringBuilder
[void]$sb.AppendLine("# gpui-kit 官方文档章节行号索引")
[void]$sb.AppendLine("")
[void]$sb.AppendLine("> 来源: https://gpui-kit.com/llms-full.txt（本文档对应生成时点的 gpui-kit 最新版，通常领先本地锁定版本，具体 API 需与项目实际版本源码交叉验证）")
[void]$sb.AppendLine("> 适用: 本目录为跨项目/跨环境共享的 gpui-kit 参考资料目录，任何工作区均可按绝对路径引用；新机器重建仅需携带本脚本执行。")
[void]$sb.AppendLine("")
[void]$sb.AppendLine("> 项目版本核对基准（引用具体 API 前必须与对应版本源码交叉验证；项目内如有 [patch.crates-io] vendor 补丁，以 vendor 源码为准）：")
[void]$sb.AppendLine(">")
[void]$sb.AppendLine("> | 项目 | gpui-kit | 核对基准源码 |")
[void]$sb.AppendLine("> |---|---|---|")
if ($verRows) { [void]$sb.Append($verRows) } else { [void]$sb.AppendLine("> | （未传 -Projects，版本表为空） | | |") }
[void]$sb.AppendLine("")
[void]$sb.AppendLine("> 用法: 用 Read 工具按起始行号读取章节；每章以 --- 分隔，结束行约为下一章起始行前 2 行。中文版在 /zh-CN/ 路径对应行号处。也可用 Grep 直接在 llms-full.txt 全文检索关键词后按行号跳读。")
[void]$sb.AppendLine("")
[void]$sb.AppendLine("| 起始行 | 章节 | Source |")
[void]$sb.AppendLine("|---|---|---|")
for ($i = 1; $i -lt $lines.Count; $i++) {
    if ($lines[$i] -like 'Source: *') {
        $title = $lines[$i-2]
        [void]$sb.AppendLine("| $($i+1) | $title | $($lines[$i]) |")
    }
}
[System.IO.File]::WriteAllText($idxFile, $sb.ToString())
Write-Host "done: $idxFile ($([math]::Round((Get-Item $idxFile).Length/1KB)) KB)"