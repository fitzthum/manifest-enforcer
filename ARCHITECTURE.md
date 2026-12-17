The manifest enforcer runs inside of a Confidential Containers Kata PodVM.

The goal of the enforcer is to ensure that the workload running inside the PodVM,
matches the expectation of the user.

More specifically, the enforcer draws from configuration files in the the Init-Data,
and rootfs, as well as metadata from the container image itself.
The enforcer uses this information to ensure that the container config.json files
created inside the guest are correct.

The details of this operation are as follows. The manfist-enforcer watches
for new config.json files to be created inside the Kata PodVM.
When a file is created, the enforcer reads it and validates it based on the follow files.

1. JSON Pod Spec in Init-Data. This is the spec of the pod that is supposed to be created
   inside the guest. Any fields that are set in the pod spec, should be reflected in
   config.json (assuming they are relevant at this level). For example, if the pod spec
   specifies a command, config.json must match that command.

2. oci settings. There will be a configuration file in the rootfs called oci-settings.json.
   This captures the decisions that containerd (on the host) makes about containerization primitives.
   For example, this will have an entry for "masked paths" that specifies which paths will be masked.
   This settings file should be keyed by the oci/containerd version such that one rootfs can support
   containers created by multiple containerd versions.

3. cluster settings. the init-data will also contain a cluster settings file which captures information
   specific to the k8s cluster. For instance, config.json may contain env vars specifying various
   Kubernetes ports. These should be compared to values in the cluster settings file.

4. container image. there is also some information that the enforcer will extract from the container image
   itself. since we have multiple ways of pulling container images (host pull, guest pull), this should
   be modular. in any case, the enforcer should be able to check for default values such as an entrypoint,
   env vars, or a user in the container image. with guest-pull it can do this by reading the meta_store.json file.

5. CDI Spec. The CDI spec can tell the Kata Agent to modify the container, for instance to add ENV VARs needed
   needed by a device. We assume that this spec is setup inside the guest (for instance by NVRC) and can be
   trusted. We will expect to find these edits in the config.json.


Here are some examples of fields in config.json and how we will handle them.

1. env vars. The enforcer will calculate expected env vars by merging the env vars specified in the pod spec
   with those coming from the cluster config file, and those specified in the image.

2. uid/gid. The enforcer will first check the pod-spec for uid/gid. If they are specified in the security context,
   the enforcer might need to resolve these from names to numeric values. It can do this by parsing the passwd file
   of the container (skip this in the beginning). If there is no uid/gid specified in the pod spec, the enforcer
   checks for something specified in the container. Again it may have to resolve these values. If there is no
   uid/gid in the container either, the enforcer expects config.json to have the default uid/gid (0:0).

3. cmd/args. similar to uid/gid. check pod spec first. fall back to container image.

4. cwd. similar to cmd/args.
