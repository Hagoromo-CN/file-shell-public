# .apk-sign/ — Android 签名材料

## 密钥绝不入库

`fileshell.keystore` 及任何 `.keystore` / `.jks` 文件**不得**提交到 git。本目录仅保留此 README。

## 密钥来源

- keystore 由 CI secret 或本地环境变量注入
- 文件名：`fileshell.keystore`
- 别名：`fileshell`
- 口令：存放于仓库所有者本地安全存储（密码管理器），不出现在任何配置文件中

## 换签名后果

更换签名密钥后，已安装的老用户**必须卸载重装**（Android 不允许不同签名更新安装）。

## 本地打包

```bash
# 从环境变量读取 keystore 口令
export KEYSTORE_PASS=fileshell  # 或从密码管理器复制
zipalign -p -f 4 app-universal-release-unsigned.apk aligned.apk
apksigner sign --ks .apk-sign/fileshell.keystore --ks-key-alias fileshell \
  --ks-pass pass:$KEYSTORE_PASS --out FileShell_signed.apk aligned.apk
```
