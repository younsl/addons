# Port Forwarding

`-L` opens a tunnel through SSM instead of a shell, with no inbound port or SSH key. Pick an instance in the picker, and the tunnel starts.

```bash
ij -L 80 prod                          # instance port 80
ij -L 8080:80 prod                     # different local port
ij -L rds.example.com:3306 prod        # remote host behind the instance
ij -L 5432:rds.example.com:3306 prod   # remote host, different local port
ij -L 3306:rds.example.com:3306 -r ap-northeast-2 -t Role=bastion prod
```

| Format | Tunnel | SSM document |
|--------|--------|--------------|
| `80` | localhost:80 to instance:80 | `AWS-StartPortForwardingSession` |
| `8080:80` | localhost:8080 to instance:80 | `AWS-StartPortForwardingSession` |
| `host:3306` | localhost:3306 to host:3306 | `AWS-StartPortForwardingSessionToRemoteHost` |
| `3306:host:3306` | localhost:3306 to host:3306 | `AWS-StartPortForwardingSessionToRemoteHost` |

Press `Ctrl+C` to stop the tunnel, which also ends the session on AWS. The remote host must be reachable from the instance, not from your machine.

## Conclusion

Give a port to reach the instance itself, or a host and port to use the instance as a bastion.
