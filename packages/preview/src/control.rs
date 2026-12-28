use super::State;

impl State {
    pub(super) fn action(&mut self,action:u8) {
        match action {
            0 => { self.editing=true; }
            1 => { self.page=self.page.saturating_sub(1);self.x=0.0;self.y=0.0; }
            2 => {
                if let Some(document)=&self.document {
                    self.page=(self.page+1).min(document.pages()-1);
                }
                self.x=0.0;self.y=0.0;
            }
            3 => { self.fit=false;self.zoom=(self.zoom/1.25).max(0.05); }
            4 => { self.fit=false;self.zoom=(self.zoom*1.25).min(4.0); }
            5 => { self.fit=true;self.x=0.0;self.y=0.0; }
            _ => ()
        }
        if action!=0 { self.raster.invalidate();self.message.clear(); }
    }
}
