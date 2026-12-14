package mcp

import (
	"bufio"
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"strings"
	"sync"
)

const (
	ProtocolVersionLatest = "2025-03-26"
	ServerName            = "bit"
	ServerVersion         = "0.1.0"
)

// JSONRPCRequest is a standard JSON-RPC 2.0 request or notification.
type JSONRPCRequest struct {
	JSONRPC string          `json:"jsonrpc"`
	ID      json.RawMessage `json:"id,omitempty"`
	Method  string          `json:"method"`
	Params  json.RawMessage `json:"params,omitempty"`
}

// JSONRPCResponse is a standard JSON-RPC 2.0 response.
type JSONRPCResponse struct {
	JSONRPC string          `json:"jsonrpc"`
	ID      json.RawMessage `json:"id,omitempty"`
	Result  any             `json:"result,omitempty"`
	Error   *JSONRPCError   `json:"error,omitempty"`
}

// JSONRPCError represents a JSON-RPC 2.0 protocol error.
type JSONRPCError struct {
	Code    int    `json:"code"`
	Message string `json:"message"`
	Data    any    `json:"data,omitempty"`
}

// ToolAnnotations conveys behavioral hints to MCP hosts and agents.
type ToolAnnotations struct {
	Title           string `json:"title,omitempty"`
	ReadOnlyHint    bool   `json:"readOnlyHint,omitempty"`
	DestructiveHint bool   `json:"destructiveHint,omitempty"`
	IdempotentHint  bool   `json:"idempotentHint,omitempty"`
	OpenWorldHint   bool   `json:"openWorldHint,omitempty"`
}

// ToolDefinition declares an MCP tool and its JSON Schema.
type ToolDefinition struct {
	Name        string          `json:"name"`
	Description string          `json:"description"`
	InputSchema map[string]any  `json:"inputSchema"`
	Annotations ToolAnnotations `json:"annotations,omitempty"`
	Handler     ToolHandler     `json:"-"`
}

// ToolHandler executes a tool call and returns structured data or an error.
type ToolHandler func(ctx context.Context, args map[string]any) (any, error)

// ResourceDefinition declares an MCP readable resource.
type ResourceDefinition struct {
	URI         string                                    `json:"uri"`
	Name        string                                    `json:"name"`
	Description string                                    `json:"description,omitempty"`
	MimeType    string                                    `json:"mimeType,omitempty"`
	Read        func(ctx context.Context) (string, error) `json:"-"`
}

// PromptArgument describes a parameter for an MCP prompt template.
type PromptArgument struct {
	Name        string `json:"name"`
	Description string `json:"description,omitempty"`
	Required    bool   `json:"required,omitempty"`
}

// PromptDefinition declares a reusable workflow prompt for MCP clients.
type PromptDefinition struct {
	Name        string                                                 `json:"name"`
	Description string                                                 `json:"description,omitempty"`
	Arguments   []PromptArgument                                       `json:"arguments,omitempty"`
	Render      func(args map[string]string) ([]map[string]any, error) `json:"-"`
}

// ProtocolServer implements MCP JSON-RPC 2.0 over stdio and Streamable HTTP.
type ProtocolServer struct {
	instructions string
	tools        []ToolDefinition
	toolMap      map[string]ToolDefinition
	resources    []ResourceDefinition
	resourceMap  map[string]ResourceDefinition
	prompts      []PromptDefinition
	promptMap    map[string]PromptDefinition
	mu           sync.RWMutex
	sessions     map[string]bool
}

// NewProtocolServer creates an empty MCP protocol dispatcher.
func NewProtocolServer(instructions string) *ProtocolServer {
	return &ProtocolServer{
		instructions: instructions,
		toolMap:      make(map[string]ToolDefinition),
		resourceMap:  make(map[string]ResourceDefinition),
		promptMap:    make(map[string]PromptDefinition),
		sessions:     make(map[string]bool),
	}
}

func (s *ProtocolServer) RegisterTool(t ToolDefinition) {
	s.tools = append(s.tools, t)
	s.toolMap[t.Name] = t
}

func (s *ProtocolServer) RegisterResource(r ResourceDefinition) {
	s.resources = append(s.resources, r)
	s.resourceMap[r.URI] = r
}

func (s *ProtocolServer) RegisterPrompt(p PromptDefinition) {
	s.prompts = append(s.prompts, p)
	s.promptMap[p.Name] = p
}

// HandleRequest processes a single JSON-RPC 2.0 request. Notifications return nil response.
func (s *ProtocolServer) HandleRequest(ctx context.Context, req JSONRPCRequest) *JSONRPCResponse {
	if strings.HasPrefix(req.Method, "notifications/") {
		return nil
	}

	resp := &JSONRPCResponse{
		JSONRPC: "2.0",
		ID:      req.ID,
	}

	switch req.Method {
	case "initialize":
		var params struct {
			ProtocolVersion string `json:"protocolVersion"`
		}
		_ = json.Unmarshal(req.Params, &params)
		ver := ProtocolVersionLatest
		if params.ProtocolVersion == "2024-11-05" || params.ProtocolVersion == "2025-03-26" {
			ver = params.ProtocolVersion
		}
		resp.Result = map[string]any{
			"protocolVersion": ver,
			"capabilities": map[string]any{
				"tools":     map[string]any{"listChanged": false},
				"resources": map[string]any{"subscribe": false, "listChanged": false},
				"prompts":   map[string]any{"listChanged": false},
			},
			"serverInfo": map[string]any{
				"name":    ServerName,
				"version": ServerVersion,
			},
			"instructions": s.instructions,
		}

	case "ping":
		resp.Result = map[string]any{}

	case "tools/list":
		resp.Result = map[string]any{"tools": s.tools}

	case "tools/call":
		var params struct {
			Name      string         `json:"name"`
			Arguments map[string]any `json:"arguments"`
		}
		if err := json.Unmarshal(req.Params, &params); err != nil {
			resp.Error = &JSONRPCError{Code: -32602, Message: "invalid tools/call params: " + err.Error()}
			return resp
		}
		tool, ok := s.toolMap[params.Name]
		if !ok {
			resp.Error = &JSONRPCError{Code: -32602, Message: "unknown tool: " + params.Name}
			return resp
		}
		if params.Arguments == nil {
			params.Arguments = map[string]any{}
		}
		result, err := tool.Handler(ctx, params.Arguments)
		if err != nil {
			errPayload, _ := json.MarshalIndent(map[string]any{"error": err.Error()}, "", "  ")
			resp.Result = map[string]any{
				"content": []map[string]any{{"type": "text", "text": string(errPayload)}},
				"isError": true,
			}
			return resp
		}
		textBytes, _ := json.MarshalIndent(result, "", "  ")
		resp.Result = map[string]any{
			"content":           []map[string]any{{"type": "text", "text": string(textBytes)}},
			"structuredContent": result,
			"isError":           false,
		}

	case "resources/list":
		resp.Result = map[string]any{"resources": s.resources}

	case "resources/read":
		var params struct {
			URI string `json:"uri"`
		}
		if err := json.Unmarshal(req.Params, &params); err != nil {
			resp.Error = &JSONRPCError{Code: -32602, Message: "invalid resources/read params"}
			return resp
		}
		res, ok := s.resourceMap[params.URI]
		if !ok {
			resp.Error = &JSONRPCError{Code: -32002, Message: "resource not found: " + params.URI}
			return resp
		}
		text, err := res.Read(ctx)
		if err != nil {
			resp.Error = &JSONRPCError{Code: -32603, Message: err.Error()}
			return resp
		}
		resp.Result = map[string]any{
			"contents": []map[string]any{
				{"uri": res.URI, "mimeType": res.MimeType, "text": text},
			},
		}

	case "prompts/list":
		resp.Result = map[string]any{"prompts": s.prompts}

	case "prompts/get":
		var params struct {
			Name      string            `json:"name"`
			Arguments map[string]string `json:"arguments"`
		}
		if err := json.Unmarshal(req.Params, &params); err != nil {
			resp.Error = &JSONRPCError{Code: -32602, Message: "invalid prompts/get params"}
			return resp
		}
		pr, ok := s.promptMap[params.Name]
		if !ok {
			resp.Error = &JSONRPCError{Code: -32602, Message: "unknown prompt: " + params.Name}
			return resp
		}
		msgs, err := pr.Render(params.Arguments)
		if err != nil {
			resp.Error = &JSONRPCError{Code: -32603, Message: err.Error()}
			return resp
		}
		resp.Result = map[string]any{
			"description": pr.Description,
			"messages":    msgs,
		}

	default:
		resp.Error = &JSONRPCError{Code: -32601, Message: "method not found: " + req.Method}
	}

	return resp
}

// ServeStdio runs the MCP JSON-RPC loop over newline-delimited reader/writer streams.
func (s *ProtocolServer) ServeStdio(ctx context.Context, r io.Reader, w io.Writer) error {
	scanner := bufio.NewScanner(r)
	// Allow large .torrent metadata or file lists over stdio (8 MiB buffer).
	scanner.Buffer(make([]byte, 64*1024), 8*1024*1024)
	enc := json.NewEncoder(w)
	var writeMu sync.Mutex

	for scanner.Scan() {
		select {
		case <-ctx.Done():
			return ctx.Err()
		default:
		}
		line := strings.TrimSpace(scanner.Text())
		if line == "" {
			continue
		}
		var req JSONRPCRequest
		if err := json.Unmarshal([]byte(line), &req); err != nil {
			writeMu.Lock()
			_ = enc.Encode(&JSONRPCResponse{
				JSONRPC: "2.0",
				Error:   &JSONRPCError{Code: -32700, Message: "parse error: " + err.Error()},
			})
			writeMu.Unlock()
			continue
		}
		resp := s.HandleRequest(ctx, req)
		if resp == nil {
			continue
		}
		writeMu.Lock()
		err := enc.Encode(resp)
		writeMu.Unlock()
		if err != nil {
			return err
		}
	}
	return scanner.Err()
}

// HTTPHandler serves MCP Streamable HTTP on /mcp.
func (s *ProtocolServer) HTTPHandler() http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("/mcp", func(w http.ResponseWriter, r *http.Request) {
		switch r.Method {
		case http.MethodPost:
			var req JSONRPCRequest
			if err := json.NewDecoder(io.LimitReader(r.Body, 4<<20)).Decode(&req); err != nil {
				http.Error(w, "invalid JSON-RPC body", http.StatusBadRequest)
				return
			}
			sid := r.Header.Get("Mcp-Session-Id")
			if req.Method == "initialize" && sid == "" {
				sid = newSessionID()
				s.mu.Lock()
				s.sessions[sid] = true
				s.mu.Unlock()
			}
			if sid != "" {
				w.Header().Set("Mcp-Session-Id", sid)
			}
			resp := s.HandleRequest(r.Context(), req)
			if resp == nil {
				w.WriteHeader(http.StatusAccepted)
				return
			}
			w.Header().Set("Content-Type", "application/json")
			_ = json.NewEncoder(w).Encode(resp)

		case http.MethodDelete:
			sid := r.Header.Get("Mcp-Session-Id")
			if sid != "" {
				s.mu.Lock()
				delete(s.sessions, sid)
				s.mu.Unlock()
			}
			w.WriteHeader(http.StatusNoContent)

		case http.MethodGet:
			w.Header().Set("Content-Type", "application/json")
			_ = json.NewEncoder(w).Encode(map[string]any{
				"server":   ServerName,
				"version":  ServerVersion,
				"protocol": ProtocolVersionLatest,
				"endpoint": "/mcp",
			})

		default:
			w.WriteHeader(http.StatusMethodNotAllowed)
		}
	})
	return mux
}

func newSessionID() string {
	var b [16]byte
	_, _ = rand.Read(b[:])
	return hex.EncodeToString(b[:])
}

func fmtErr(msg string) error {
	return fmt.Errorf("%s", msg)
}
