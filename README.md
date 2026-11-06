TODO:

- [ ] mounts — `[{"destination": "/proc", "type": "proc", "source": "proc", "options": [...]}, ...]`
- [x] process.args — `["/bin/sh", "-c", "sleep 3600"]`
- [x] process.env — `["PATH=/usr/local/bin:...", "KUBERNETES_SERVICE_PORT=443", ...]`
- [x] process.cwd — `"/"`
- [x] process.user.uid/gid — `{"uid": 0, "gid": 0}`
- [x] process.user.additionalGids — `[0]`
- [x] process.terminal — `false` ??
- [x] process.capabilities — `{"bounding": ["CAP_FSETID", ...], "effective": [...], ...}`
- [x] process.noNewPrivileges — `false`
- [ ] annotations — `{"io.kubernetes.cri.container-name": "keep-sandbox-running", ...}` ??
- [x] linux.namespaces — `[{"type": "ipc", "path": "/var/run/sandbox-ns/ipc"}, ...]`
- [x] linux.maskedPaths — `["/proc/asound", "/proc/acpi", ...]`
- [x] linux.readonlyPaths — `["/proc/bus", "/proc/fs", ...]`

Not verified by enforcer
- process.apparmorProfile — `"cri-containerd.apparmor.d"` -- not used
- linux.cgroupsPath — `"kubepods-burstable-pod...slice:cri-containerd:..."` -- kata agent
- linux.resources.memory — `{"disableOOMKiller": false}` -- not confidential
- process.oomScoreAdj — `999` -- not confidential
