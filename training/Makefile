FASTCHESS_REV := 3d2abf715aaa6420eb5a6810610390be1e9f8743
FASTCHESS_DIR := ../target/fastchess

.PHONY: fastchess
fastchess:
	@if ! test -d $(FASTCHESS_DIR)/.git; then \
		git init -q $(FASTCHESS_DIR) && \
		git -C $(FASTCHESS_DIR) fetch --depth=1 https://github.com/Disservin/fastchess.git $(FASTCHESS_REV) && \
		git -C $(FASTCHESS_DIR) checkout --detach FETCH_HEAD; \
	fi
	test "$$(git -C $(FASTCHESS_DIR) rev-parse HEAD)" = "$(FASTCHESS_REV)"
	$(MAKE) -C $(FASTCHESS_DIR)
