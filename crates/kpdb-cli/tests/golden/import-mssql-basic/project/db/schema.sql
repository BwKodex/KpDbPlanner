/****** A small SQL Server schema, in the style of SSMS "Generate Scripts" ******/
USE [Shop]
GO
SET ANSI_NULLS ON
GO
SET QUOTED_IDENTIFIER ON
GO
CREATE SCHEMA [billing]
GO
CREATE SEQUENCE [dbo].[TicketSeq]
 AS [bigint]
 START WITH 1000
 INCREMENT BY 1
 MINVALUE 1
 NO CYCLE
GO
CREATE TABLE [dbo].[Customer](
	[Id] [int] IDENTITY(1,1) NOT NULL,
	[Email] [nvarchar](255) NOT NULL,
	[Bio] [nvarchar](max) NULL,
	[Credit] [decimal](12, 2) NOT NULL,
	[IsVip] [bit] NOT NULL CONSTRAINT [DF_Customer_IsVip] DEFAULT ((0)),
	[PublicId] [uniqueidentifier] NOT NULL DEFAULT (newid()),
	[Created] [datetime2](7) NOT NULL DEFAULT (sysutcdatetime()),
	[Ticket] [bigint] NULL DEFAULT (NEXT VALUE FOR [dbo].[TicketSeq]),
	[Upper] AS (upper([Email])) PERSISTED,
 CONSTRAINT [PK_Customer] PRIMARY KEY CLUSTERED ([Id] ASC)
 WITH (PAD_INDEX = OFF, STATISTICS_NORECOMPUTE = OFF, IGNORE_DUP_KEY = OFF, ALLOW_ROW_LOCKS = ON, ALLOW_PAGE_LOCKS = ON) ON [PRIMARY],
 CONSTRAINT [UQ_Customer_Email] UNIQUE NONCLUSTERED ([Email] ASC)
 WITH (PAD_INDEX = OFF, STATISTICS_NORECOMPUTE = OFF, IGNORE_DUP_KEY = OFF, ALLOW_ROW_LOCKS = ON, ALLOW_PAGE_LOCKS = ON) ON [PRIMARY]
) ON [PRIMARY] TEXTIMAGE_ON [PRIMARY]
GO
CREATE TABLE [dbo].[Order](
	[Id] [bigint] IDENTITY(1,1) NOT NULL,
	[CustomerId] [int] NOT NULL,
	[Total] [money] NOT NULL,
 CONSTRAINT [PK_Order] PRIMARY KEY CLUSTERED ([Id] ASC) ON [PRIMARY]
) ON [PRIMARY]
GO
CREATE TABLE [billing].[Invoice](
	[Id] [int] NOT NULL,
	[OrderId] [bigint] NOT NULL,
 CONSTRAINT [PK_Invoice] PRIMARY KEY CLUSTERED ([Id] ASC) ON [PRIMARY]
) ON [PRIMARY]
GO
CREATE NONCLUSTERED INDEX [IX_Order_Customer] ON [dbo].[Order] ([CustomerId] ASC) INCLUDE ([Total])
GO
CREATE NONCLUSTERED INDEX [IX_Customer_Vip] ON [dbo].[Customer] ([IsVip] ASC) WHERE ([IsVip]=(1))
GO
CREATE NONCLUSTERED COLUMNSTORE INDEX [CS_Order] ON [dbo].[Order] ([Total])
GO
ALTER TABLE [dbo].[Order]  WITH CHECK ADD  CONSTRAINT [FK_Order_Customer] FOREIGN KEY([CustomerId])
REFERENCES [dbo].[Customer] ([Id])
ON DELETE CASCADE
GO
ALTER TABLE [dbo].[Order] CHECK CONSTRAINT [FK_Order_Customer]
GO
ALTER TABLE [billing].[Invoice]  WITH CHECK ADD  CONSTRAINT [FK_Invoice_Order] FOREIGN KEY([OrderId])
REFERENCES [dbo].[Order] ([Id])
GO
ALTER TABLE [dbo].[Order]  WITH CHECK ADD  CONSTRAINT [CK_Order_Total] CHECK  (([Total]>=(0)))
GO
CREATE VIEW [dbo].[OpenOrders]
AS
SELECT o.Id, o.Total FROM dbo.[Order] AS o
GO
CREATE TRIGGER [dbo].[trg_Order_Insert] ON [dbo].[Order] AFTER INSERT AS
BEGIN
	SET NOCOUNT ON;
	UPDATE dbo.[Order] SET Total = Total WHERE Id IN (SELECT Id FROM inserted);
END
GO
CREATE PROCEDURE [dbo].[usp_Cleanup] AS
BEGIN
	DELETE FROM dbo.[Order] WHERE Total = 0;
END
GO
EXEC sys.sp_addextendedproperty @name=N'MS_Description', @value=N'People who buy things' , @level0type=N'SCHEMA',@level0name=N'dbo', @level1type=N'TABLE',@level1name=N'Customer'
GO
EXEC sys.sp_addextendedproperty @name=N'MS_Description', @value=N'Login address' , @level0type=N'SCHEMA',@level0name=N'dbo', @level1type=N'TABLE',@level1name=N'Customer', @level2type=N'COLUMN',@level2name=N'Email'
GO
CREATE USER [reporter] FOR LOGIN [reporter]
GO
GRANT SELECT ON [dbo].[Customer] TO [reporter]
GO
