CHROME ?= $(shell command -v google-chrome-stable 2>/dev/null || command -v chromium 2>/dev/null || echo "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
HERE := $(patsubst %/,%,$(dir $(abspath $(lastword $(MAKEFILE_LIST)))))
SRC := $(HERE)/index.html
PDF := $(HERE)/resume.pdf
TMP := $(HERE)/.resume.pdf.tmp

.PHONY: pdf
# Chrome stamps the render time into the PDF. Both stamps are fixed-length, so a constant keeps the xref offsets valid and the output reproducible.
pdf:
	@test -x "$(CHROME)" || { echo "chrome not found: $(CHROME)"; exit 1; }
	@"$(CHROME)" --headless --disable-gpu --no-sandbox --no-pdf-header-footer \
		--print-to-pdf="$(TMP)" "file://$(SRC)" 2>/dev/null
	@perl -pi -e "s/D:\d{14}\+00'00'/D:19700101000000+00'00'/g" "$(TMP)"
	@if cmp -s "$(TMP)" "$(PDF)"; then \
		rm -f "$(TMP)"; echo "resume.pdf up to date"; \
	else \
		mv "$(TMP)" "$(PDF)"; echo "regenerated resume.pdf"; \
	fi
