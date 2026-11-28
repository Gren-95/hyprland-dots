# ipu-bridge-noir

The kernel's `ipu-bridge` (drivers/media/pci/intel/ipu-bridge.c, v7.3.4) with
one line removed: the Himax HM1092 IR sensor (ACPI `HIMX1092`).

## Why

Kernel 7.3 added HIMX1092 to ipu-bridge's sensor list, but no kernel has the
HM1092 sensor driver yet (a series is under review on linux-media). On
laptops with both an RGB camera and an HM1092 IR camera behind the Intel
IPU6 (Dell Latitude 7x40, XPS 9x40), the IPU6 then waits for an IR sensor
that never binds. Its v4l2-async notifier never completes, so the RGB
sensor never gets its `/dev/v4l-subdev*` node, and libcamera fails with
`Failed to create sensor for 'ov02c10 …': -2`. Root's
`/sys/kernel/debug/v4l2-async/pending_async_subdevices` shows the wait:

```
ipu6:
 [fwnode] dev=nil, node=HIMX1092-2/port@0/endpoint@0
```

Without the entry the IR sensor is not connected, and the RGB camera works.

## Install

`dots.sh setup` installs it on a machine that has a HIMX1092 device and no
hm1092 driver: the `dkms` package, this folder to
`/usr/src/ipu-bridge-noir-7.3`, `dkms install`, and `ipu-bridge-noir.conf` to
`/etc/depmod.d/` so this module wins over the kernel's. It takes effect after
a restart. `doctor.sh` warns while the kernel's own module is in use.

DKMS builds it for 7.3 kernels only (`BUILD_EXCLUSIVE_KERNEL`). For a newer
kernel, refresh `ipu-bridge.c` from that kernel's source with the HIMX1092
entry removed, and raise `PACKAGE_VERSION`.

## Remove

Once the kernel has the HM1092 driver (`modinfo hm1092`), the IR camera binds
and this is no longer needed:

```bash
sudo dkms remove ipu-bridge-noir/7.3 --all
sudo rm -r /usr/src/ipu-bridge-noir-7.3 /etc/depmod.d/ipu-bridge-noir.conf
sudo depmod -a
```
