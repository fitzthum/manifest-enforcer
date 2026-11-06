TODO:

- [ ] mounts — `[{"destination": "/proc", "type": "proc", "source": "proc", "options": [...]}, ...]`
- [x] process.args — `["/bin/sh", "-c", "sleep 3600"]`
- [ ] process.env — `["PATH=/usr/local/bin:...", "KUBERNETES_SERVICE_PORT=443", ...]`
- [x] process.cwd — `"/"`
- [x] process.user.uid/gid — `{"uid": 0, "gid": 0}`
- [x] process.user.additionalGids — `[0]`
- [ ] process.terminal — `false` ??
- [ ] process.capabilities — `{"bounding": ["CAP_FSETID", ...], "effective": [...], ...}`
- [ ] process.noNewPrivileges — `false`
- [ ] process.apparmorProfile — `"cri-containerd.apparmor.d"` ??
- [ ] process.oomScoreAdj — `999` ??
- [ ] annotations — `{"io.kubernetes.cri.container-name": "keep-sandbox-running", ...}` ??
- [ ] linux.resources.memory — `{"disableOOMKiller": false}` ??
- [ ] linux.cgroupsPath — `"kubepods-burstable-pod...slice:cri-containerd:..."` ??
- [ ] linux.namespaces — `[{"type": "ipc", "path": "/var/run/sandbox-ns/ipc"}, ...]`
- [ ] linux.maskedPaths — `["/proc/asound", "/proc/acpi", ...]`
- [ ] linux.readonlyPaths — `["/proc/bus", "/proc/fs", ...]`
