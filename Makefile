BINARY := bit
MODULE := github.com/Boulea7/bit
VERSION ?= $(shell git describe --tags --always --dirty 2>/dev/null || echo "0.1.0-dev")
COMMIT  ?= $(shell git rev-parse --short HEAD 2>/dev/null || echo "none")
DATE    ?= $(shell date -u +"%Y-%m-%dT%H:%M:%SZ")
LDFLAGS := -s -w -X $(MODULE)/internal/cli.Version=$(VERSION) -X $(MODULE)/internal/cli.Commit=$(COMMIT) -X $(MODULE)/internal/cli.BuildDate=$(DATE)

.PHONY: build install test test-race vet fmt clean check

build:
	go build -ldflags "$(LDFLAGS)" -o bin/$(BINARY) ./cmd/bit

install:
	go install -ldflags "$(LDFLAGS)" ./cmd/bit

test:
	go test -v ./...

test-race:
	go test -race -count=1 ./...

vet:
	go vet ./...

fmt:
	gofmt -s -w .

check: fmt vet test-race

clean:
	rm -rf bin dist coverage.out coverage.html
