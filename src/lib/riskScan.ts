// A quick, heuristic look at code before the user runs it. It is NOT a security boundary:
// it can miss things, and obfuscated code gets past it. Its job is to point out the obvious
// dangerous operations so the confirmation dialog can say what the code seems to do.

export type RiskLevel = 'none' | 'caution' | 'high'

export interface RiskFinding {
  level: Exclude<RiskLevel, 'none'>
  label: string
  line: number
}

interface Rule {
  level: 'caution' | 'high'
  label: string
  pattern: RegExp
}

const RULES: Rule[] = [
  { level: 'high', label: 'Deletes files or folders', pattern: /\b(rmtree|shutil\.rmtree|os\.(remove|unlink|rmdir|removedirs)|fs\.(rm|rmSync|unlink|unlinkSync|rmdir|rmdirSync)|Remove-Item|rm\s+-[a-z]*r|rmdir\s+\/s|\bdel\s+\/[a-z]*s)\b/i },
  { level: 'high', label: 'Formats disks or changes partitions', pattern: /\b(format\s+[a-z]:|diskpart|mkfs|dd\s+if=)/i },
  { level: 'high', label: 'Changes the registry or system settings', pattern: /\b(reg\s+(add|delete)|winreg|HKEY_|Set-ItemProperty|schtasks|bcdedit|netsh|sc\s+(create|delete))\b/i },
  { level: 'high', label: 'Changes permissions, ownership or security settings', pattern: /(\bchmod\s+(-[a-z]+\s+)*0?777\b|\bchown\s+-[a-z]*R|\btakeown\b|\bicacls\b[^\n]*\/grant|Set-ExecutionPolicy|Add-MpPreference|\bfs\.(chmod|chmodSync)\s*\()/i },
  { level: 'high', label: 'Writes to system folders', pattern: /(['"\s>]|^)(C:\\Windows\b|\/etc\/[a-z])/i },
  { level: 'high', label: 'Shuts down or restarts the computer', pattern: /\b(shutdown|Restart-Computer|Stop-Computer)\b/i },
  { level: 'high', label: 'Downloads and runs code', pattern: /(curl|wget|Invoke-WebRequest|iwr)[^\n]*\|\s*(sh|bash|iex|python)|Invoke-Expression|\biex\s*\(/i },
  { level: 'high', label: 'Runs encoded or hidden commands', pattern: /(-enc(odedcommand)?\s|base64\s+-d|FromBase64String|b64decode\s*\()/i },
  { level: 'caution', label: 'Runs other programs or shell commands', pattern: /\b(os\.system|subprocess|Popen|child_process|exec(Sync)?\s*\(|spawn(Sync)?\s*\(|ShellExecute|Start-Process|cmd\s*\/c|powershell)\b/i },
  { level: 'caution', label: 'Uses the network', pattern: /\b(requests\.|urllib|http\.client|socket\.|fetch\s*\(|axios|XMLHttpRequest|WebSocket|net\.connect|https?:\/\/)/i },
  { level: 'caution', label: 'Reads or writes files outside a temp folder', pattern: /\b(open\s*\([^)]*['"][wa]|writeFile(Sync)?|appendFile(Sync)?|Path\.home|expanduser|os\.environ|process\.env|USERPROFILE|APPDATA)\b/i },
  { level: 'caution', label: 'Loops forever', pattern: /\bwhile\s*\(?\s*(True|1|true)\s*\)?\s*[:{]|for\s*\(\s*;\s*;\s*\)/ },
]

export function scanCode(code: string): { level: RiskLevel; findings: RiskFinding[] } {
  const findings: RiskFinding[] = []
  const lines = code.split('\n').slice(0, 5000)
  for (const rule of RULES) {
    for (let i = 0; i < lines.length; i++) {
      if (lines[i].length < 2000 && rule.pattern.test(lines[i])) {
        findings.push({ level: rule.level, label: rule.label, line: i + 1 })
        break // one finding per rule is enough to explain it
      }
    }
  }
  const level: RiskLevel = findings.some((f) => f.level === 'high')
    ? 'high'
    : findings.length > 0
      ? 'caution'
      : 'none'
  return { level, findings }
}

/** Text for the confirmation dialog. */
export function riskMessage(findings: RiskFinding[]): string {
  if (findings.length === 0) return ''
  const lines = findings.map((f) => `• ${f.label} (line ${f.line})`)
  return `This code appears to:\n${lines.join('\n')}\n\n(This check is a rough guide, not protection. Read the code before you run it.)`
}
