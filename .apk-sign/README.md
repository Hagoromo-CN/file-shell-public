# .apk-sign/ — Android 签名材料

## 密钥绝不入库

任何 `.keystore` / `.jks` 文件**不得**提交到 git。本目录仅保留此 README。

## 密钥轮换（2027-01）

旧 keystore（`fileshell.keystore`）已于 2027-01 作废（曾入库 commit `ea3436a`，视为已泄漏）。
新 keystore：`fileshell-2027.keystore`，别名 `fileshell`，口令存放于密码管理器。

## 密钥来源

- keystore 由 CI secret 或本地环境变量注入
- 文件名：`fileshell-2027.keystore`
- 别名：`fileshell`
- 口令：存放于仓库所有者密码管理器，不出现在任何配置文件中

## 换签名后果

更换签名密钥后，已安装的老用户**必须卸载重装**（Android 不允许不同签名更新安装）。

## 本地打包

```bash
export KEYSTORE_PASS=<从密码管理器读取>
zipalign -p -f 4 app-universal-release-unsigned.apk aligned.apk
apksigner sign --ks .apk-sign/fileshell-2027.keystore --ks-key-alias fileshell \
  --ks-pass pass:$KEYSTORE_PASS --out FileShell_signed.apk aligned.apk
```
