# Post-Quantum TLS

> Available since app version 0.2.0.

Traffic recorded today can be decrypted later by a quantum computer. ij offers the X25519MLKEM768 hybrid key exchange first on every AWS connection, and falls back to a classical group when the other side lacks it.

| Connection | Opened by | Negotiated with AWS |
|------------|-----------|---------------------|
| STS, EC2, and SSO API | ij | X25519MLKEM768 |
| SSM API | AWS CLI | X25519MLKEM768 |
| Session data of shells and tunnels | session-manager-plugin | X25519MLKEM768 |

Measured in ap-northeast-2 with AWS CLI 2.39.4 and plugin 1.2.936.0. The link between AWS and the SSM Agent on the instance is outside the control of ij and was not measured.

## The plugin setting

The plugin ships with the hybrid turned off, so ij starts it with `GODEBUG=tlsmlkem=1`, appended to any `GODEBUG` you already set. A session you open with `aws ssm start-session` does not get this. Export the variable yourself there:

```bash
GODEBUG=tlsmlkem=1 aws ssm start-session --target i-0123456789abcdef0
```

## Conclusion

Sessions opened through ij are post-quantum from your machine to AWS, with nothing to configure.
