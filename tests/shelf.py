"""Logical test points in the bottom history shelf (96 DPI)."""


class Shelf:
    def __init__(self, app, total, page=0, details=False, workspace=False):
        width, height = app.size
        if workspace and width >= 980:
            width -= max(363, min(590, width * .348))
        available = min(width - 32, 646)
        controls, nav = (62, 56) if available < 370 else (96, 86)
        room = available - controls - nav - 6
        self.limit = max(1, int(room / (202 if details else 150)))
        self.count = min(self.limit, total - page * self.limit)
        assert self.count > 0
        self.paged = total > self.limit
        slots = self.limit if self.paged else self.count
        self.stride = min(262 if details else 214,
                          (available - controls - (nav+6 if self.paged else 0)) / slots)
        used = self.stride * self.count + (nav+6 if self.paged else 0) + controls
        self.left = (width+available)/2-used if self.paged else (width-used)/2
        self.end = self.left + used
        self.y = height - (74 if workspace else 188) - (27 if details else 17)
        self.options = (round(self.end-controls+controls/3), self.y)
        self.hide = (round(self.end-17), self.y)
        self.nav = nav

    def card(self, index=0, offset=None):
        assert 0 <= index < self.count
        if offset is None:
            offset = (self.stride-6)*.4
        elif offset < 0:
            offset += self.stride-6
        return round(self.left+index*self.stride+offset), self.y

    def page(self, older):
        assert self.paged
        x = self.left + self.stride*self.count
        return round(x + (self.nav-16 if older else 16)), self.y


def popup(app, anchor, count, row, shelf=False):
    x, y = anchor
    height = min(365, 36*count+14)
    above = y+height > app.size[1]-18 or (shelf and y >= height+16 and y > app.size[1]/2)
    top = max(8, y-height-8) if above else y+12
    return min(x+40, app.size[0]-84), top+25+36*row
