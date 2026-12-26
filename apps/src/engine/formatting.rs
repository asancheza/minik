use super::*;

impl Engine<'_> {
    pub(super) fn box_parent(&self, id: u16) -> Result<u16, Error> {
        let mut parent = self.nodes[id as usize].parent;
        for _ in 0..32 {
            if parent == NONE || self.nodes[parent as usize].style.display != 5 {
                return Ok(parent);
            }
            parent = self.nodes[parent as usize].parent;
        }
        Err(Error::Depth)
    }

    pub(super) fn contents_interactive(&self, id: u16, fallback: u16) -> Result<u16, Error> {
        let mut parent = self.nodes[id as usize].parent;
        for _ in 0..32 {
            if parent == NONE {
                return Ok(fallback);
            }
            let n = self.nodes[parent as usize];
            if n.style.display != 5 {
                return Ok(fallback);
            }
            if n.href.len > 0
                || n.handler.len > 0
                || n.callback != NONE
                || self.text(n.tag) == "button"
            {
                return Ok(parent);
            }
            parent = n.parent;
        }
        Err(Error::Depth)
    }

    fn formatting_sibling(&mut self, boundary: u16, mut child: u16) -> Result<u16, Error> {
        for _ in 0..32 {
            let node = self.nodes[child as usize];
            if node.next != NONE {
                return Ok(node.next);
            }
            if node.parent == boundary {
                return Ok(NONE);
            }
            if node.parent == NONE || self.nodes[node.parent as usize].style.display != 5 {
                return Err(Error::Html);
            }
            self.layout_step()?;
            child = node.parent;
        }
        Err(Error::Depth)
    }

    fn formatting_descendant(&mut self, boundary: u16, mut child: u16) -> Result<u16, Error> {
        // Each descent is charged; empty sibling wrappers may exceed DOM depth
        // without recursion, but cannot exceed the shared operation budget.
        while child != NONE {
            let node = self.nodes[child as usize];
            if node.style.display != 5 {
                return Ok(child);
            }
            self.layout_step()?;
            child = if node.first != NONE && !matches!(self.text(node.tag), "img" | "svg" | "video")
            {
                node.first
            } else {
                self.formatting_sibling(boundary, child)?
            };
        }
        Ok(NONE)
    }

    pub(super) fn formatting_first(&mut self, parent: u16) -> Result<u16, Error> {
        self.formatting_descendant(parent, self.nodes[parent as usize].first)
    }

    pub(super) fn formatting_next(&mut self, parent: u16, child: u16) -> Result<u16, Error> {
        let next = self.formatting_sibling(parent, child)?;
        self.formatting_descendant(parent, next)
    }
}
