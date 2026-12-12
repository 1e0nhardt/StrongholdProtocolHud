; 安装器钩子（ADR-0182 §4）：卸载时删掉 HUD 自己建的那条防火墙入站放行规则。
;
; 为什么必须删：规则是 `netsniff.rs::ensure_firewall_rule()` 在**每次启动**按当前 exe 的
; 全路径重建的（名字固定 `StrongholdHUD-NetTap`）。卸载之后那条规则会指向一个已被删掉的
; 文件路径——用户看不到它、也不知道该删哪条，等于在系统防火墙里留下一份没有主人的放行项。
;
; 为什么能做（这也是安装模式改成 perMachine 的原因之一）：`netsh advfirewall` 要管理员。
; 安装器与卸载器现在都以管理员身份跑，钩子里直接调即可；currentUser 模式下这一步是做不到的。
;
; 用 `nsExec::ExecToLog` 而不是 `nsExec::Exec`：失败时把 netsh 的输出留在安装日志里，
; 卸载**不因为这条失败而中断**（规则可能本来就不存在，或用户手工删过）。

!macro NSIS_HOOK_POSTUNINSTALL
  DetailPrint "Removing firewall rule: StrongholdHUD-NetTap"
  nsExec::ExecToLog '"$SYSDIR\netsh.exe" advfirewall firewall delete rule name="StrongholdHUD-NetTap"'
  Pop $0
  DetailPrint "Firewall rule cleanup exit code: $0"
!macroend
