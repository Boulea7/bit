package cli

import (
	"fmt"
	"strings"

	"github.com/spf13/cobra"
)

func (a *App) addOrganizeCommands(root *cobra.Command) {
	catCmd := &cobra.Command{
		Use:     "categories",
		Aliases: []string{"cat"},
		Short:   "Manage torrent categories",
	}
	catCmd.AddCommand(&cobra.Command{
		Use:   "list",
		Short: "List categories",
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			cats, err := b.ListCategories(cmd.Context())
			if err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(cats)
			}
			rows := make([][]string, 0, len(cats))
			for _, c := range cats {
				rows = append(rows, []string{c.Name, c.SavePath})
			}
			a.printTable([]string{"NAME", "SAVE_PATH"}, rows)
			return nil
		},
	})

	var savePath string
	createCat := &cobra.Command{
		Use:   "create <name>",
		Short: "Create or update a category",
		Args:  cobra.ExactArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			if err := b.CreateCategory(cmd.Context(), args[0], savePath); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true, "name": args[0], "save_path": savePath})
			}
			fmt.Fprintf(a.Out, "Category %q saved.\n", args[0])
			return nil
		},
	}
	createCat.Flags().StringVar(&savePath, "save-path", "", "Category save directory")
	catCmd.AddCommand(createCat)

	catCmd.AddCommand(&cobra.Command{
		Use:   "remove <name...>",
		Short: "Remove categories",
		Args:  cobra.MinimumNArgs(1),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			if err := b.RemoveCategories(cmd.Context(), args); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true})
			}
			fmt.Fprintln(a.Out, "Categories removed.")
			return nil
		},
	})
	catCmd.AddCommand(&cobra.Command{
		Use:   "set <category> <hash...>",
		Short: "Assign a category to torrents",
		Args:  cobra.MinimumNArgs(2),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			if err := b.SetCategory(cmd.Context(), args[1:], args[0]); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true, "category": args[0]})
			}
			fmt.Fprintf(a.Out, "Assigned category %q to %d torrent(s).\n", args[0], len(args)-1)
			return nil
		},
	})
	root.AddCommand(catCmd)

	tagsCmd := &cobra.Command{
		Use:   "tags",
		Short: "Manage torrent tags",
	}
	tagsCmd.AddCommand(&cobra.Command{
		Use:   "list",
		Short: "List all tags",
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			tags, err := b.ListTags(cmd.Context())
			if err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(tags)
			}
			fmt.Fprintln(a.Out, strings.Join(tags, "\n"))
			return nil
		},
	})
	tagsCmd.AddCommand(&cobra.Command{
		Use:   "add <tag1,tag2> <hash...>",
		Short: "Add tags to torrents",
		Args:  cobra.MinimumNArgs(2),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			tags := strings.Split(args[0], ",")
			if err := b.AddTags(cmd.Context(), args[1:], tags); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true, "tags": tags})
			}
			fmt.Fprintln(a.Out, "Tags added.")
			return nil
		},
	})
	tagsCmd.AddCommand(&cobra.Command{
		Use:   "remove <tag1,tag2> <hash...>",
		Short: "Remove tags from torrents",
		Args:  cobra.MinimumNArgs(2),
		RunE: func(cmd *cobra.Command, args []string) error {
			b, err := a.backend()
			if err != nil {
				return err
			}
			tags := strings.Split(args[0], ",")
			if err := b.RemoveTags(cmd.Context(), args[1:], tags); err != nil {
				return err
			}
			if a.wantsStructured() {
				return a.emitStructured(map[string]any{"ok": true, "tags": tags})
			}
			fmt.Fprintln(a.Out, "Tags removed.")
			return nil
		},
	})
	root.AddCommand(tagsCmd)
}
