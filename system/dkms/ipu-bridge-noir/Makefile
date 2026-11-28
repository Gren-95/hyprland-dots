# Out-of-tree build of ipu-bridge.c; dkms.conf passes KERNELDIR.
obj-m := ipu-bridge.o

KERNELDIR ?= /lib/modules/$(shell uname -r)/build

all:
	$(MAKE) -C $(KERNELDIR) M=$(CURDIR) modules

clean:
	$(MAKE) -C $(KERNELDIR) M=$(CURDIR) clean
